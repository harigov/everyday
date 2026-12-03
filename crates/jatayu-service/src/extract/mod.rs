//! Extraction: one door from "a file" to words the assistant can reason
//! over, whatever the file is. See `docs/plans/extraction.md`.
//!
//! A file's words are got one of three ways ([`Reading`]):
//!
//! - **Parsed** -- a PDF, an EPUB, Markdown, text, a web page, Word,
//!   PowerPoint, Excel, OpenDocument, CSV, RTF -- by the pure-Rust readers in
//!   [`crate::documents::parse`], in the parse worker, cheaply and on demand;
//!   cached in the cache directory like any parsed document.
//! - **Listened to** -- a recording or a film -- by [`media`]: its tags and
//!   chapters read, music told from speech, and its speech transcribed by
//!   the transcriber chosen in Settings → Models into timed paragraphs.
//! - **Looked at** -- a picture -- by [`picture`]: described, with any words
//!   it shows, by the Small model (else the Medium one).
//!
//! All three end as a [`DocText`], so the reader, the search index and the
//! assistant's document tools read a transcript or a description exactly
//! as they read a book. What took a model to make is kept for good
//! ([`kept`]): beside the vault, sealed, keyed by the file's content hash,
//! never in the files folder.
//!
//! # Who calls it
//!
//! - **The Files index** ([`crate::documents::task`]): every indexable file;
//!   media it has no words for yet go to the [`queue`] at the back.
//! - **The assistant's document tools**, through
//!   [`crate::documents::ToolDocuments`]: a file it was handed or asked about,
//!   at the front of the queue, waiting up to [`TOOL_WAIT`] for it.
//! - **A file handed over in chat** ([`queue::prefetch`]): started the moment
//!   it arrives, so its words are ready, or nearly, when the model asks.
//! - **A mail attachment** -- bytes in no catalog -- through
//!   [`text_of_bytes`], from the mail tools' `read_attachment`.
//!
//! The words are somebody else's, every one: whoever shows them to a model
//! puts them under `untrusted_text`.

pub mod bytes;
pub mod kept;
pub mod media;
pub mod picture;
pub mod queue;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use jatayu_core::Vault;
pub use jatayu_core::documents::Reading;
use jatayu_core::documents::{
    ContentKind, ContentsState, DocBlockKind, DocFormat, DocText, FileContents,
};
use jatayu_core::error::{Error, Result as CoreResult};
use jatayu_core::files::{FileEntry, FileOrigin, FileStatus, FilesSettings};

use crate::documents::LoadError;
use crate::service::Service;

/// How long an assistant's tool waits for a recording to be transcribed or
/// a picture described before answering that it is still at work. A few
/// minutes of speech transcribe well inside it on the processor.
pub const TOOL_WAIT: Duration = Duration::from_secs(90);

/// Whether a caller may start a transcription or a description and wait
/// for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spend {
    /// Only what is kept, or can be parsed now: never a model.
    No,
    /// Start it at the front of the queue if it is not kept, and wait up to
    /// this long for it.
    Wait(Duration),
}

/// Bytes in no catalog: a mail attachment.
#[derive(Debug, Clone, Copy)]
pub struct Bytes<'a> {
    /// As the sender named it. Somebody else's words.
    pub name: &'a str,
    /// As declared; sniffed again before it is trusted.
    pub mime: &'a str,
    pub bytes: &'a [u8],
}

/// How far a recording's listening has got, shared between the worker and
/// whoever asks for the status.
#[derive(Debug, Default)]
pub struct Progress {
    pub done_ms: AtomicU64,
    pub total_ms: AtomicU64,
}

impl Progress {
    pub fn set(&self, done_ms: u64, total_ms: u64) {
        self.done_ms.store(done_ms, Ordering::Relaxed);
        self.total_ms.store(total_ms, Ordering::Relaxed);
    }

    pub fn get(&self) -> (u64, u64) {
        (self.done_ms.load(Ordering::Relaxed), self.total_ms.load(Ordering::Relaxed))
    }
}

/// The content hash the catalog keys files by (BLAKE3, hex), for bytes in
/// no catalog: so an attachment read here and later saved to Files is read
/// once.
pub fn hash_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Whether a kept text is the last word on its file, so nothing carries on
/// from it: a transcription that reached the end, music (read by its tags
/// and lyrics unless asked for by name) and a picture's description.
pub(crate) fn is_final(text: &DocText) -> bool {
    text.media
        .as_ref()
        .is_none_or(|m| m.complete || matches!(m.kind, ContentKind::Music | ContentKind::Picture))
}

/// [`is_final`], under what Settings say now. Music read from its tags is
/// the last word only while music is not to be transcribed: switching
/// `transcribe_music` on later makes it worth listening to. Only a text made
/// from the tags alone is asked again (no warning, which a music-taken
/// recording that was listened to for a while carries): one that was heard
/// and taken for music would be taken for it again.
pub fn is_final_for(text: &DocText, settings: &FilesSettings) -> bool {
    is_final(text) && !(settings.transcribe_music && is_tags_only(text))
}

/// Whether a kept text is music's tags and lyrics and no more, which no
/// listening was done for. The one test of it: the index and the queue both
/// ask this.
pub(crate) fn is_tags_only(text: &DocText) -> bool {
    text.warnings.is_empty()
        && text
            .media
            .as_ref()
            .is_some_and(|m| m.kind == ContentKind::Music && m.source.starts_with("The tags"))
}

/// The sentence for a process that runs no extract task: the words are made
/// by the app that holds the vault, and a wait here would be for a job
/// nothing will take.
fn no_worker(name: &str) -> String {
    format!(
        "The words of {name} are made by the app that has this vault open, and it has not \
         made them yet."
    )
}

/// How a recording, a film or a picture is put, for a sentence.
fn what_is_done(format: DocFormat) -> &'static str {
    match format.reading() {
        Reading::Look => "looked at",
        _ => "listened to",
    }
}

/// The words of a catalogued file, however they have to be got.
///
/// A document is parsed (or read from the cache). A recording, a film or a
/// picture is read from [`kept`] if it has been listened to or looked at;
/// otherwise, with [`Spend::Wait`], it is put at the front of the [`queue`]
/// and waited for, and if it is still at work when the wait is up the
/// answer is an error saying how far it has got and to ask again. With
/// [`Spend::No`] a recording not yet heard is an error saying so. A
/// transcript saved partway is read as it is, and marked
/// ([`jatayu_core::documents::MediaFacts::complete`]).
///
/// Refuses what [`crate::documents::readable`] refuses: Health's files,
/// files that are missing or in the trash, and files nothing reads.
/// Blocking: call it from the blocking pool (a tool already runs there).
pub fn text_of_file(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    file: &FileEntry,
    spend: Spend,
) -> CoreResult<Arc<DocText>> {
    let state = svc.documents().map_err(|e| Error::Invalid(e.to_string()))?;
    let format = crate::documents::readable(file)?;
    if !format.is_media() {
        return state.text(vault, file);
    }
    let first = state.load_as(vault, file, false);
    let settings = vault.files_settings().unwrap_or_default();
    let Spend::Wait(within) = spend else { return first.map_err(LoadError::into_error) };
    // Nothing here will take the job: say so now, as for `Spend::No`, and
    // not after ninety seconds of waiting.
    if !queue::can_run(vault) {
        return match first {
            Err(LoadError::NotYet(_)) => Err(Error::Invalid(no_worker(&clean_name(&file.name)))),
            other => other.map_err(LoadError::into_error),
        };
    }
    match first {
        Ok(text) if is_final_for(&text, &settings) => return Ok(text),
        // Saved partway, or not read: asked for, and waited on.
        Err(LoadError::NotYet(_)) | Ok(_) => {}
        Err(e) => return Err(e.into_error()),
    }
    queue::ask_file(svc, file, queue::Priority::Asked, false);
    wait(svc, &file.hash, within);
    match state.load_as(vault, file, false) {
        Ok(text) => Ok(text),
        Err(LoadError::NotYet(not_yet)) => {
            Err(Error::Invalid(unfinished(svc, &file.hash, &file.name, format, &not_yet)))
        }
        Err(e) => Err(e.into_error()),
    }
}

/// What to say when the wait is over and the words are not there: why the
/// lane is stopped, or how far it has got.
fn unfinished(svc: &Service, hash: &str, name: &str, format: DocFormat, not_yet: &str) -> String {
    let name = clean_name(name);
    if let Some(why) = queue::blocked_reason(svc, hash) {
        return format!("{name} cannot be {} just now: {why}", what_is_done(format));
    }
    if let Some((done, total)) = queue::progress_of_hash(svc, hash) {
        if total > 0 {
            return format!(
                "{name} is still being {}: {} of {} minutes done. Ask again in a few minutes.",
                what_is_done(format),
                done / 60_000,
                total.div_ceil(60_000)
            );
        }
        return format!(
            "{name} is still being {}. Ask again in a few minutes.",
            what_is_done(format)
        );
    }
    if queue::is_queued(svc, hash) {
        return format!(
            "{name} is waiting its turn to be {}. Ask again in a few minutes.",
            what_is_done(format)
        );
    }
    not_yet.to_string()
}

/// Wait up to `within` for content `hash` to be kept, if there is a runtime
/// to wait on. Blocking.
pub(crate) fn wait(svc: &Arc<Service>, hash: &str, within: Duration) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    runtime.block_on(queue::wait_for(svc, hash, within));
}

/// A name somebody else gave a file, fit to put in a sentence: no control
/// characters, not longer than a line.
pub(crate) fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(120).collect()
}

/// The words of bytes in no catalog -- [`Bytes`] -- read as a catalogued
/// file of that name and type would be. Parsed formats are cached in the
/// cache directory by hash; a recording or a picture is written to a private
/// scratch copy, read through the [`queue`] at the front, and kept like a
/// catalogued one. Blocking.
pub fn text_of_bytes(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    bytes: Bytes<'_>,
    spend: Spend,
) -> CoreResult<Arc<DocText>> {
    bytes::text_of_bytes(svc, vault, bytes, spend)
}

/// "Read now": a recording, a film or a picture goes to the front of the
/// queue whatever the switches in Settings → Files say and wherever the file
/// is, an earlier failure forgotten, music transcribed too. A document is
/// simply read. Answers with where it then stands. Blocking.
pub fn read_now(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    file: &FileEntry,
) -> CoreResult<FileContents> {
    let state = svc.documents().map_err(|e| Error::Invalid(e.to_string()))?;
    let format = crate::documents::readable(file)?;
    if format.is_media() {
        if file.hash.is_empty() {
            return Err(Error::Invalid(format!(
                "{} is new, and Files has not finished reading it yet; try again in a minute",
                clean_name(&file.name)
            )));
        }
        state.kept().forget_failure(&file.hash);
        state.progress().failed.remove(&file.id);
        queue::ask_file(svc, file, queue::Priority::Asked, true);
    }
    contents(svc, vault, file)
}

/// Where one file's words stand, for its inspector (`file_contents`).
/// Blocking.
///
/// A document is read (from the cache when it has been) so its first words
/// can be shown; a recording, a film or a picture is only looked up -- never
/// listened to or looked at -- and says, when it has not been read, whether
/// it is waiting, at work, or why nothing will read it unasked.
pub fn contents(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    file: &FileEntry,
) -> CoreResult<FileContents> {
    let state = svc.documents().map_err(|e| Error::Invalid(e.to_string()))?;
    let mut out = FileContents {
        file: file.id,
        format: None,
        state: ContentsState::Unsupported,
        reason: String::new(),
        media: None,
        excerpt: String::new(),
        text_in_picture: String::new(),
        sections: Vec::new(),
        words: 0,
        done_ms: 0,
        total_ms: 0,
        indexed: false,
    };
    let refused = |out: &mut FileContents, why: String| {
        out.state = ContentsState::Unsupported;
        out.reason = why;
    };
    if file.origin == FileOrigin::Health {
        refused(
            &mut out,
            "It is one of Health's files, which are read only by Health.".to_string(),
        );
        return Ok(out);
    }
    let Some(format) = DocFormat::of_file(file) else {
        refused(
            &mut out,
            "Nothing here reads a file like this: documents, recordings, films and pictures are read."
                .to_string(),
        );
        return Ok(out);
    };
    out.format = Some(format);
    match file.status {
        FileStatus::Present => {}
        FileStatus::Trashed { .. } => {
            refused(&mut out, "It is in the trash.".to_string());
            return Ok(out);
        }
        FileStatus::Missing { .. } => {
            refused(&mut out, "It has gone missing from the files folder.".to_string());
            return Ok(out);
        }
    }
    let settings = vault.files_settings()?;
    let queued = format.is_media().then(|| queue::state_of(svc, file.id)).flatten();

    match state.load_as(vault, file, false) {
        Ok(text) => {
            fill(&mut out, &text);
            out.indexed = state
                .index()
                .and_then(|index| index.version(file.id).ok().flatten())
                .is_some_and(|version| version == state.version_of(file));
            out.state = ContentsState::Ready;
            if !is_final_for(&text, &settings) || queued.is_some() {
                // Saved partway, or being read again: the words so far are
                // shown beside where the work stands.
                let waiting = queued.is_none();
                set_unread(svc, &mut out, file, format, &settings, queued);
                // A reading that failed after it was saved partway is not
                // waiting for anything: say so, and offer "Try again".
                if waiting && let Some(why) = state.kept().failure(&file.hash) {
                    out.state = ContentsState::Failed;
                    out.reason = why;
                }
            } else if text.media.as_ref().is_some_and(|m| m.kind == ContentKind::Music)
                && !settings.transcribe_music
            {
                out.reason = "Music is not transcribed; its tags and lyrics are read. \
                              \"Read now\" transcribes it."
                    .to_string();
            }
        }
        Err(LoadError::NotYet(_)) => set_unread(svc, &mut out, file, format, &settings, queued),
        Err(LoadError::Unparsable(why)) => {
            out.state = ContentsState::Failed;
            out.reason = why;
            fill_partial(&state, &mut out, file, format);
        }
        Err(LoadError::Unreadable(e)) => {
            out.state = ContentsState::Failed;
            out.reason = e.to_string();
            fill_partial(&state, &mut out, file, format);
        }
        Err(LoadError::Refused(e)) => refused(&mut out, e.to_string()),
    }
    Ok(out)
}

/// A reading that failed after it was saved partway still has its words: they
/// are counted and shown beside "Try again".
fn fill_partial(
    state: &crate::documents::DocumentsState,
    out: &mut FileContents,
    file: &FileEntry,
    format: DocFormat,
) {
    if format.is_media()
        && let Some(text) = state.kept().get(&file.hash)
    {
        fill(out, &text);
    }
}

/// The state of a recording, film or picture whose words are not all there:
/// where the queue has it, else why nothing will read it unasked, else
/// waiting for the index to find it.
fn set_unread(
    svc: &Service,
    out: &mut FileContents,
    file: &FileEntry,
    format: DocFormat,
    settings: &FilesSettings,
    queued: Option<(ContentsState, u64, u64)>,
) {
    if let Some((state, done, total)) = queued {
        out.state = state;
        out.done_ms = done;
        out.total_ms = total;
        if state == ContentsState::Waiting {
            out.reason = queue::blocked_reason(svc, &file.hash).unwrap_or_default();
        }
        return;
    }
    if let Some(why) = why_not_unasked(settings, file, format) {
        out.state = ContentsState::NotYet;
        out.reason = why;
        return;
    }
    out.state = ContentsState::Waiting;
    out.reason = queue::lane_blocked(svc, format.reading()).unwrap_or_default();
}

/// Why a recording, film or picture is not read unasked, if it is not.
fn why_not_unasked(
    settings: &FilesSettings,
    file: &FileEntry,
    format: DocFormat,
) -> Option<String> {
    if !settings.index_documents {
        return Some("Indexing documents is switched off in Settings \u{2192} Files.".into());
    }
    match format.reading() {
        Reading::Listen => {
            if !settings.transcribe_recordings {
                return Some(
                    "Transcribing recordings is switched off in Settings \u{2192} Files.".into(),
                );
            }
            if file.origin == FileOrigin::Feed {
                return Some(
                    "A podcast episode is transcribed from the Feed, not by the index.".into(),
                );
            }
        }
        Reading::Look => {
            if !settings.describe_pictures {
                return Some(
                    "Describing pictures is switched off in Settings \u{2192} Files.".into(),
                );
            }
        }
        Reading::Parse => {}
    }
    if file.is_sealed() {
        return Some("It is sealed in the vault, so it is read only when asked for.".into());
    }
    if !settings.indexes(file) {
        return Some("It is outside the folders Settings \u{2192} Files reads.".into());
    }
    None
}

/// How much of a text's start an inspector shows.
const EXCERPT_CHARS: usize = 800;

/// The most sections an inspector lists.
const MAX_SECTIONS: usize = 200;

/// What an inspector shows of `text`: its first words, the words a picture
/// shows, its sections, its facts.
fn fill(out: &mut FileContents, text: &DocText) {
    out.media = text.media.clone();
    out.words = text.word_count() as u64;
    out.sections = text.sections.iter().take(MAX_SECTIONS).cloned().collect();
    let mut excerpt = String::new();
    for block in &text.blocks {
        // A picture's words and the heading over them are shown on their own
        // (`text_in_picture`), so its excerpt is its description alone.
        let apart = block.kind == DocBlockKind::Code
            || (text.format == DocFormat::Image && block.kind == DocBlockKind::Heading);
        if apart || block.text.trim().is_empty() {
            continue;
        }
        if !excerpt.is_empty() {
            excerpt.push('\n');
        }
        excerpt.push_str(block.text.trim());
        if excerpt.chars().count() >= EXCERPT_CHARS {
            break;
        }
    }
    out.excerpt = excerpt.chars().take(EXCERPT_CHARS).collect();
    out.text_in_picture = text
        .blocks
        .iter()
        .filter(|b| b.kind == DocBlockKind::Code && text.format == DocFormat::Image)
        .map(|b| b.text.trim_end())
        .collect::<Vec<_>>()
        .join("\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::VaultConfig;
    use jatayu_core::documents::{DocBlock, DocChapter, MediaFacts};
    use jatayu_core::files::ImportOptions;

    fn open() -> (tempfile::TempDir, tempfile::TempDir, Arc<Service>, Arc<Vault>) {
        let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let config = VaultConfig { password: None, ..Default::default() };
        let vault = jatayu_vault::create(home.path(), config).unwrap();
        let svc = Arc::new(Service::new());
        let vault = svc.set(vault);
        vault.set_up_files_folder(Some(folder.path())).unwrap();
        (home, folder, svc, vault)
    }

    fn import(vault: &Vault, name: &str, bytes: &[u8]) -> FileEntry {
        vault.import_bytes(bytes, name, &ImportOptions::new(FileOrigin::Files)).unwrap()
    }

    /// A transcript as a listener leaves it: two paragraphs, a minute apart.
    fn transcript(complete: bool) -> DocText {
        let mut text = DocText::new(DocFormat::Audio);
        text.blocks = vec![
            DocBlock { text: "Good evening.".into(), at_ms: Some(0), ..DocBlock::default() },
            DocBlock {
                text: "Tonight, the quokka.".into(),
                at_ms: Some(60_000),
                ..DocBlock::default()
            },
        ];
        text.chapters = vec![DocChapter { first_block: 0, blocks: 2, href: String::new() }];
        text.media =
            Some(MediaFacts { complete, duration_ms: Some(120_000), ..Default::default() });
        text
    }

    #[test]
    fn a_kept_transcript_is_read_through_the_door_and_has_an_outline() {
        let (_h, _f, svc, vault) = open();
        let state = svc.documents().unwrap();
        let file = import(&vault, "talk.mp3", b"not really sound");

        let said = text_of_file(&svc, &vault, &file, Spend::No).unwrap_err().to_string();
        assert!(said.contains("talk.mp3") && said.contains("not been listened to"), "{said}");

        state.kept().put(&file.hash, &transcript(true)).unwrap();
        let text = text_of_file(&svc, &vault, &file, Spend::No).unwrap();
        assert_eq!(text.blocks[1].at_ms, Some(60_000));

        let outline = state.outline(&vault, &file).unwrap();
        assert_eq!(outline.format, DocFormat::Audio);
        assert_eq!(outline.blocks, 2);
        assert_eq!(outline.media.as_ref().and_then(|m| m.duration_ms), Some(120_000));
        let chapter = state.chapter(&vault, &file, 0).unwrap();
        assert_eq!(chapter.blocks.len(), 2);
        assert_eq!(chapter.blocks[1].at_ms, Some(60_000));
        assert_eq!(state.version_of(&file), state.kept().version(&file.hash));
    }

    /// Music read from its tags is the last word only while music is not to
    /// be transcribed; one that was heard and taken for music stays so.
    #[test]
    fn music_from_its_tags_is_final_only_while_music_is_not_transcribed() {
        let music = |source: &str, warning: Option<&str>| {
            let mut text = DocText::new(DocFormat::Audio);
            text.media = Some(MediaFacts {
                kind: ContentKind::Music,
                complete: true,
                source: source.into(),
                ..Default::default()
            });
            text.warnings.extend(warning.map(String::from));
            text
        };
        let (mut off, mut on) = (FilesSettings::default(), FilesSettings::default());
        (off.transcribe_music, on.transcribe_music) = (false, true);

        let tags = music("The tags in the file", None);
        assert!(is_final_for(&tags, &off));
        assert!(!is_final_for(&tags, &on), "switching it on makes it worth hearing");
        let heard = music("The tags in the file", Some("Little speech: taken for music."));
        assert!(is_final_for(&heard, &on), "it would be taken for music again");
        let said = music("Transcribed by a model", None);
        assert!(is_final_for(&said, &on));
        assert!(!is_final_for(&transcript(false), &off));
    }

    /// A recording with a checkpoint and a remembered failure is neither
    /// waiting nor ready: it failed, and "Try again" is offered.
    #[test]
    fn a_partial_text_with_a_failure_is_failed_with_its_words_counted() {
        let (_h, _f, svc, vault) = open();
        let state = svc.documents().unwrap();
        let file = import(&vault, "book.mp3", b"a long book");
        state.kept().put(&file.hash, &transcript(false)).unwrap();
        let c = contents(&svc, &vault, &file).unwrap();
        assert_eq!(c.state, ContentsState::Waiting);

        state.kept().remember_failure(&file.hash, "The transcriber went away.").unwrap();
        let c = contents(&svc, &vault, &file).unwrap();
        assert_eq!(c.state, ContentsState::Failed);
        assert!(c.reason.contains("went away") && c.words > 0, "{c:?}");
    }

    #[test]
    fn a_failure_is_said_in_its_own_words_and_a_partial_text_is_still_readable() {
        let (_h, _f, svc, vault) = open();
        let state = svc.documents().unwrap();
        let broken = import(&vault, "broken.mp3", b"no sound");
        state.kept().remember_failure(&broken.hash, "It has no sound track.").unwrap();
        let said = text_of_file(&svc, &vault, &broken, Spend::No).unwrap_err().to_string();
        assert!(said.contains("no sound track"), "{said}");

        let long = import(&vault, "long.mp3", b"a long one");
        state.kept().put(&long.hash, &transcript(false)).unwrap();
        let partial = text_of_file(&svc, &vault, &long, Spend::No).unwrap();
        assert_eq!(partial.media.as_ref().map(|m| m.complete), Some(false));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_tool_that_waits_for_a_recording_nobody_is_working_on_says_it_is_waiting() {
        let (_h, _f, svc, vault) = open();
        let file = import(&vault, "memo.m4a", b"a memo");
        let (s, v, f) = (svc.clone(), vault.clone(), file.clone());
        let said = tokio::task::spawn_blocking(move || {
            text_of_file(&s, &v, &f, Spend::Wait(Duration::from_millis(150)))
        })
        .await
        .unwrap()
        .unwrap_err()
        .to_string();
        assert!(said.contains("memo.m4a") && said.contains("waiting its turn"), "{said}");
        assert!(said.contains("Ask again"), "{said}");
        // It was asked for, at the front.
        assert_eq!(queue::state_of(&svc, file.id).map(|s| s.0), Some(ContentsState::Waiting));
    }

    #[test]
    fn contents_says_where_each_kind_of_file_stands() {
        let (_h, _f, svc, vault) = open();
        let state = svc.documents().unwrap();

        let zip = import(&vault, "holiday.zip", b"PK\x03\x04");
        let c = contents(&svc, &vault, &zip).unwrap();
        assert_eq!((c.state, c.format), (ContentsState::Unsupported, None));
        assert!(!c.reason.is_empty());

        let options = jatayu_core::files::ImportOptions {
            encrypted: Some(true),
            ..ImportOptions::new(FileOrigin::Health)
        };
        let labs = vault.import_bytes(b"labs", "labs.mp3", &options).unwrap();
        let c = contents(&svc, &vault, &labs).unwrap();
        assert_eq!(c.state, ContentsState::Unsupported);
        assert!(c.reason.contains("Health"), "{}", c.reason);

        let notes =
            import(&vault, "notes.txt", b"Mortimer came down the hill.\n\nThe inn was shut.");
        let c = contents(&svc, &vault, &notes).unwrap();
        assert_eq!(c.state, ContentsState::Ready);
        assert!(c.excerpt.contains("Mortimer") && c.words >= 8, "{c:?}");

        // A recording not yet heard: the index will get to it.
        let talk = import(&vault, "talk.mp3", b"some sound");
        let c = contents(&svc, &vault, &talk).unwrap();
        assert_eq!((c.state, c.format), (ContentsState::Waiting, Some(DocFormat::Audio)));

        // With the switch off, nothing reads it unasked, and it says why.
        let mut settings = vault.files_settings().unwrap();
        settings.transcribe_recordings = false;
        vault.save_files_settings(&settings).unwrap();
        let c = contents(&svc, &vault, &talk).unwrap();
        assert_eq!(c.state, ContentsState::NotYet);
        assert!(c.reason.contains("switched off"), "{}", c.reason);

        // "Read now" queues it whatever the switch says.
        let c = read_now(&svc, &vault, &talk).unwrap();
        assert_eq!(c.state, ContentsState::Waiting);

        // Heard: ready, with its first words and sections.
        state.kept().put(&talk.hash, &transcript(true)).unwrap();
        let c = contents(&svc, &vault, &talk).unwrap();
        assert!(c.excerpt.starts_with("Good evening."), "{c:?}");
        assert_eq!(c.media.as_ref().and_then(|m| m.duration_ms), Some(120_000));

        // Tried and failed.
        let bad = import(&vault, "bad.mp3", b"bad sound");
        state.kept().remember_failure(&bad.hash, "It has no sound track.").unwrap();
        let c = contents(&svc, &vault, &bad).unwrap();
        assert_eq!((c.state, c.reason.as_str()), (ContentsState::Failed, "It has no sound track."));
    }

    #[test]
    fn what_a_picture_shows_in_words_is_set_apart_from_its_description() {
        let (_h, _f, svc, vault) = open();
        let state = svc.documents().unwrap();
        let picture = import(&vault, "sign.png", b"\x89PNG\r\n\x1a\n sign");
        let mut text = DocText::new(DocFormat::Image);
        text.blocks = vec![
            DocBlock { text: "A road sign.".into(), ..DocBlock::default() },
            DocBlock {
                kind: DocBlockKind::Code,
                text: "STOP\nAll ways".into(),
                ..DocBlock::default()
            },
        ];
        text.media = Some(MediaFacts { kind: ContentKind::Picture, ..Default::default() });
        state.kept().put(&picture.hash, &text).unwrap();
        let c = contents(&svc, &vault, &picture).unwrap();
        assert_eq!(c.state, ContentsState::Ready);
        assert_eq!(c.text_in_picture, "STOP\nAll ways");
        assert_eq!(c.excerpt, "A road sign.");
    }

    #[test]
    fn bytes_in_no_catalog_are_read_as_a_file_of_that_name_would_be_and_kept_by_hash() {
        let (_h, _f, svc, vault) = open();
        let csv =
            Bytes { name: "budget.csv", mime: "text/csv", bytes: b"item,cost\ntea,3\nmilk,2\n" };
        let text = text_of_bytes(&svc, &vault, csv, Spend::No).unwrap();
        assert!(text.blocks.iter().any(|b| b.text.contains("milk")), "{text:?}");
        // Asked again: from the cache, by the bytes' hash.
        let state = svc.documents().unwrap();
        let key = state
            .cache()
            .name(&crate::documents::cache::DocCache::identity_of_hash(&hash_bytes(csv.bytes)));
        assert!(state.cache().get(&key).is_some());

        // What nothing reads is refused in words, and the sender's name, which
        // reaches a model outside `untrusted_text`, is not in them.
        let zip = Bytes { name: "a\u{7}b.zip", mime: "application/zip", bytes: b"PK\x03\x04" };
        let said = text_of_bytes(&svc, &vault, zip, Spend::No).unwrap_err().to_string();
        assert!(said.contains("The attachment") && !said.contains("b.zip"), "{said}");

        // A recording with words kept for its hash is read without a model.
        let sound = Bytes { name: "voice.mp3", mime: "audio/mpeg", bytes: b"some sound" };
        let said = text_of_bytes(&svc, &vault, sound, Spend::No).unwrap_err().to_string();
        assert!(said.contains("not been listened to"), "{said}");
        state.kept().put(&hash_bytes(sound.bytes), &transcript(true)).unwrap();
        let text = text_of_bytes(&svc, &vault, sound, Spend::No).unwrap();
        assert_eq!(text.blocks[0].text, "Good evening.");
    }

    #[test]
    fn a_text_is_final_when_nothing_carries_on_from_it() {
        assert!(is_final(&transcript(true)));
        assert!(!is_final(&transcript(false)));
        let mut music = transcript(false);
        music.media.as_mut().unwrap().kind = ContentKind::Music;
        assert!(is_final(&music), "music is read by its tags, and that is all of it");
        assert!(is_final(&DocText::new(DocFormat::Text)));
    }
}
