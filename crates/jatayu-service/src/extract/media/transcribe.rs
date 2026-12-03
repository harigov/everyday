//! What was said in a recording or a film, as a timed [`DocText`]: the
//! orchestration of listening -- a plain copy of a sealed file, the probe,
//! music left untranscribed, a Feed transcript reused, the transcriber run
//! with checkpoints and resumed from one. See `docs/plans/extraction.md`.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use jatayu_core::Vault;
use jatayu_core::documents::{
    ContentKind, DocBlock, DocBlockKind, DocChapter, DocFormat, DocText, MediaFacts,
};
use jatayu_core::files::FilesSettings;
use jatayu_core::meeting::vocab::MeetingWords;
use jatayu_core::news::transcript::{PARAGRAPH_MS, TimedText, paragraphs, parse_markdown};
use jatayu_core::text::one_line;

use super::chapters::Chapter;
use super::probe::Probed;
use crate::error::{CommandError, CommandResult, codes};
use crate::extract::Progress;
use crate::service::blocking;
use crate::speech::recording::{Hearing, listen};
use crate::speech::transcribe::Hints;

/// How much sound is listened to between one checkpoint and the next: ten
/// minutes. A restart or a lock loses at most that much listening.
const CHECKPOINT_MS: u64 = 10 * 60_000;

/// How much of a recording the music guard listens to before it judges,
/// when the recording is longer than that.
const GUARD_MS: u64 = 10 * 60_000;

/// A recording shorter than this is never taken for music: a voice memo of
/// a minute is as short as a jingle, and checking it saves nothing.
const GUARD_MIN_MS: u64 = 2 * 60_000;

/// Fewer words a minute than this, over what the guard listened to, is
/// music: a podcast says a hundred and more, a slow audiobook sixty.
const GUARD_WORDS_PER_MINUTE: u64 = 15;

/// What a person is told when no transcriber is set up. The queue treats
/// its code ([`codes::UNSUPPORTED`]) as *blocked*, not as a failure.
const NO_TRANSCRIBER: &str =
    "Choose a transcriber in Settings \u{2192} Models to transcribe recordings.";

/// A recording or a film to listen to.
pub struct Listening<'a> {
    pub vault: &'a Arc<Vault>,
    /// A plain, readable copy of it: the file itself, or a private scratch
    /// copy of a sealed one or of an attachment's bytes.
    pub path: &'a Path,
    /// Its name, for titles.
    pub name: &'a str,
    pub probed: &'a Probed,
    /// For [`FilesSettings::transcribe_music`].
    pub settings: &'a FilesSettings,
    /// What a previous run kept partway, to carry on from.
    pub resume: Option<DocText>,
    /// Transcribe it even if it is music (asked for by name).
    pub asked: bool,
}

/// Listen to `job` and say what was said, as a [`DocText`] of
/// [`DocFormat::Audio`] or `Video`: one block per paragraph (about a minute)
/// with [`DocBlock::at_ms`], a heading block at each chapter,
/// [`MediaFacts`] filled in (`complete` true at the end). Music (unless
/// asked, or [`FilesSettings::transcribe_music`]) is not transcribed: its
/// text is its tags and lyrics. `checkpoint` is handed the text so far every
/// ten minutes of sound or so, with `complete` false and `done_ms` set;
/// `progress` is kept current; `stop` ends it early (the vault locked), with
/// an error.
pub async fn transcribe(
    job: Listening<'_>,
    progress: &Progress,
    checkpoint: &(dyn Fn(&DocText) + Send + Sync),
    stop: &AtomicBool,
) -> CommandResult<DocText> {
    if is_music_unasked(&job) {
        return Ok(music_text(job.name, job.probed, format_of(job.probed), None));
    }
    let hearing = {
        let vault = job.vault.clone();
        blocking(move || Hearing::configured(&vault)).await.map_err(no_transcriber)?
    };
    let Listening { path, name, probed, resume, asked, .. } = job;
    run(
        &Arc::new(hearing),
        path,
        name,
        probed,
        resume,
        asked,
        progress,
        checkpoint,
        stop,
        CHECKPOINT_MS,
    )
    .await
}

/// Whether this is music nobody asked to have transcribed.
fn is_music_unasked(job: &Listening<'_>) -> bool {
    job.probed.facts.kind == ContentKind::Music && !job.asked && !job.settings.transcribe_music
}

/// A transcriber that cannot be had is not a failure of the recording: say
/// where to choose one, and let the queue wait. A month's share used up
/// keeps its own sentence and code.
fn no_transcriber(e: CommandError) -> CommandError {
    if e.code == codes::INVALID { CommandError::new(codes::UNSUPPORTED, NO_TRANSCRIBER) } else { e }
}

/// The listening itself, with a recogniser in hand: split from
/// [`transcribe`] so a test can bring one of its own, and the time between
/// checkpoints.
#[allow(clippy::too_many_arguments)]
async fn run(
    hearing: &Arc<Hearing>,
    path: &Path,
    name: &str,
    probed: &Probed,
    resume: Option<DocText>,
    asked: bool,
    progress: &Progress,
    checkpoint: &(dyn Fn(&DocText) + Send + Sync),
    stop: &AtomicBool,
    every_ms: u64,
) -> CommandResult<DocText> {
    if !probed.audible {
        return Err(CommandError::new(
            codes::UNREADABLE,
            "This file has no sound that can be made out, so it cannot be transcribed.",
        ));
    }
    let total = probed.facts.duration_ms;
    let (kept, from_ms) = resumed(resume.as_ref());
    progress.set(from_ms, total.unwrap_or(0));
    let hints = Hints::new(
        hearing.language.clone(),
        jatayu_core::speech::words::for_meeting(&words_of(name, probed)),
    );
    let source = format!("Transcribed by {}", hearing.label);

    // The guard only judges a recording from its start: one carried on from
    // a checkpoint is past where it looks.
    let mut guard = Guard::new(total, !asked && from_ms == 0);
    let mut fresh: Vec<TimedText> = Vec::new();
    let mut checkpointed = from_ms;
    let mut music = false;
    let listened =
        listen(hearing, &hints, path, from_ms, &progress.done_ms, stop, &mut |said, reaches| {
            fresh.extend_from_slice(said);
            if guard.judges_at(reaches) && looks_like_music(&fresh, reaches) {
                music = true;
                return ControlFlow::Break(());
            }
            if reaches >= checkpointed + every_ms {
                checkpointed = reaches;
                let so_far = both(&kept, &fresh);
                checkpoint(&assemble(&so_far, &probed.chapters, probed, &source, Some(reaches)));
            }
            ControlFlow::Continue(())
        })
        .await;
    listened?;

    let heard_to = total.unwrap_or(0).max(fresh.last().map_or(0, |t| t.end_ms));
    if !music && guard.pending() && heard_to > GUARD_MIN_MS && looks_like_music(&fresh, heard_to) {
        music = true;
    }
    if music {
        let minutes = (heard_to.min(GUARD_MS) / 60_000).max(1);
        let warning = format!(
            "Little speech in the first {minutes} minutes: this is taken for music and was not \
             transcribed. Read it now to transcribe it anyway."
        );
        // A film keeps being a film: only what it is taken for changes.
        let format = format_of(probed);
        let mut as_music = probed.clone();
        as_music.facts.kind = ContentKind::Music;
        return Ok(music_text(name, &as_music, format, Some(warning)));
    }
    if let Some(total) = total {
        progress.set(total, total);
    }
    let all = both(&kept, &fresh);
    let mut text = assemble(&all, &probed.chapters, probed, &source, None);
    if all.is_empty() {
        text.warnings.push("No speech could be made out in this recording.".into());
    }
    Ok(text)
}

/// What was said before (already in paragraphs) and what has been said
/// since, gathered into paragraphs.
fn both(kept: &[TimedText], fresh: &[TimedText]) -> Vec<TimedText> {
    let mut all = kept.to_vec();
    all.extend(paragraphs(fresh, PARAGRAPH_MS));
    all
}

/// What a text saved partway has to carry on from: its timed paragraphs,
/// each ending where the next begins (the last where the listening got to),
/// and where in the recording to listen from. Nothing, from the start, for a
/// text that is whole, is not a recording's, or has nothing yet.
fn resumed(text: Option<&DocText>) -> (Vec<TimedText>, u64) {
    let Some(text) = text else { return (Vec::new(), 0) };
    let Some(media) = text.media.as_ref().filter(|m| !m.complete && m.done_ms > 0) else {
        return (Vec::new(), 0);
    };
    let said: Vec<(u64, &str)> = text
        .blocks
        .iter()
        .filter(|b| b.kind == DocBlockKind::Paragraph)
        .filter_map(|b| b.at_ms.map(|at| (at, b.text.as_str())))
        .collect();
    let kept = said
        .iter()
        .enumerate()
        .map(|(i, &(start_ms, words))| TimedText {
            start_ms,
            end_ms: said.get(i + 1).map_or(media.done_ms, |next| next.0).max(start_ms),
            text: words.to_string(),
            speaker: None,
        })
        .collect();
    (kept, media.done_ms)
}

/// Whether the music guard still has its say, and when.
struct Guard {
    /// How far in it judges; `None` when it never does (asked for by name,
    /// carried on, or too short to be worth it).
    at_ms: Option<u64>,
    done: bool,
}

impl Guard {
    fn new(duration_ms: Option<u64>, on: bool) -> Self {
        let at_ms = (on && duration_ms.is_none_or(|d| d > GUARD_MIN_MS))
            .then(|| duration_ms.map_or(GUARD_MS, |d| d.min(GUARD_MS)));
        Self { at_ms, done: false }
    }

    /// Whether to judge now that the listening reaches `reaches_ms`, once.
    fn judges_at(&mut self, reaches_ms: u64) -> bool {
        match self.at_ms {
            Some(at) if !self.done && reaches_ms >= at => {
                self.done = true;
                true
            }
            _ => false,
        }
    }

    /// Whether it has not judged yet but would: a short recording is never
    /// heard as far as its length, the last turn ending before the file does.
    fn pending(&mut self) -> bool {
        let pending = self.at_ms.is_some() && !self.done;
        self.done = true;
        pending
    }
}

/// Fewer than [`GUARD_WORDS_PER_MINUTE`] words a minute over `heard_ms` of
/// sound.
fn looks_like_music(said: &[TimedText], heard_ms: u64) -> bool {
    let words = said.iter().map(|t| t.text.split_whitespace().count() as u64).sum::<u64>();
    let minutes = heard_ms.max(60_000) as f64 / 60_000.0;
    (words as f64 / minutes) < GUARD_WORDS_PER_MINUTE as f64
}

/// What the recogniser is to expect: the title and album, the author's name
/// and the unusual words of the chapter titles. Single cleaned words, so
/// nothing a file's tags say can reach the recogniser as an instruction.
fn words_of(name: &str, probed: &Probed) -> MeetingWords {
    let title = one_line(&probed.meta.title);
    let title = if title.is_empty() { stem(name).to_string() } else { title };
    let title = match one_line(&probed.facts.album).as_str() {
        "" => title,
        album => format!("{album}. {title}"),
    };
    let chapters: Vec<&str> = probed.chapters.iter().map(|c| c.title.as_str()).collect();
    MeetingWords {
        title,
        names: probed.meta.authors.clone(),
        topics: jatayu_core::speech::words::meeting_topics(&chapters.join("\n")),
        ..MeetingWords::default()
    }
}

/// A file's name without its extension.
fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && extension.len() <= 5 => stem,
        _ => name,
    }
}

/// `text` with every character that could be markup written as text.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn format_of(probed: &Probed) -> DocFormat {
    if probed.facts.kind == ContentKind::Video { DocFormat::Video } else { DocFormat::Audio }
}

/// The facts of a recording, as far as its file says: the rest is for the
/// listener.
fn facts_of(probed: &Probed, source: &str, complete: bool, done_ms: u64) -> MediaFacts {
    MediaFacts {
        source: source.to_string(),
        complete,
        done_ms,
        picture: String::new(),
        people: None,
        ..probed.facts.clone()
    }
}

/// A text made of timed `paragraphs`, with a level-1 heading at each of the
/// file's `chapters`, made-up pages, sections that carry the chapters'
/// times and one chapter for the reader. `partway` is how far the listening
/// had got when a text is saved before the end (`None` for the whole): the
/// text is then marked so, and chapters that begin beyond it are left out.
/// Every word is somebody else's, and the HTML is escaped.
pub(super) fn assemble(
    paragraphs: &[TimedText],
    chapters: &[Chapter],
    probed: &Probed,
    source: &str,
    partway: Option<u64>,
) -> DocText {
    let mut text = DocText::new(format_of(probed));
    text.meta = probed.meta.clone();

    let mut chapters: Vec<&Chapter> =
        chapters.iter().filter(|c| partway.is_none_or(|done| c.start_ms <= done)).collect();
    chapters.sort_by_key(|c| c.start_ms);
    let mut chapters = chapters.into_iter().enumerate().peekable();

    let heading = |number: usize, chapter: &Chapter| {
        let title = one_line(&chapter.title);
        let title = if title.is_empty() { format!("Chapter {}", number + 1) } else { title };
        DocBlock {
            kind: DocBlockKind::Heading,
            level: 1,
            html: escape(&title),
            text: title,
            at_ms: Some(chapter.start_ms),
            ..DocBlock::default()
        }
    };
    for paragraph in paragraphs {
        while let Some((number, chapter)) =
            chapters.next_if(|(_, c)| c.start_ms <= paragraph.start_ms)
        {
            text.blocks.push(heading(number, chapter));
        }
        text.blocks.push(DocBlock {
            kind: DocBlockKind::Paragraph,
            html: escape(&paragraph.text),
            text: paragraph.text.clone(),
            at_ms: Some(paragraph.start_ms),
            ..DocBlock::default()
        });
    }
    for (number, chapter) in chapters {
        text.blocks.push(heading(number, chapter));
    }

    let heard_to = paragraphs.last().map_or(0, |p| p.end_ms);
    let done_ms = partway.unwrap_or_else(|| probed.facts.duration_ms.unwrap_or(heard_to));
    if let Some(done) = partway {
        let of = probed
            .facts
            .duration_ms
            .map(|d| format!(" of {}", jatayu_core::documents::media_clock(d)))
            .unwrap_or_default();
        text.warnings.push(format!(
            "Transcribed so far: the first {}{of}. The rest is still being listened to.",
            jatayu_core::documents::media_clock(done)
        ));
    }
    text.media = Some(facts_of(probed, source, partway.is_none(), done_ms));
    finish(&mut text);
    text
}

/// Made-up pages, sections from the headings and one chapter for the reader.
fn finish(text: &mut DocText) {
    text.assign_synthetic_pages();
    text.sections_from_headings();
    text.link_sections();
    if !text.blocks.is_empty() {
        text.chapters = vec![DocChapter {
            first_block: 0,
            blocks: text.blocks.len() as u32,
            href: String::new(),
        }];
    }
}

/// What music has to read: its title, who made it and where from, and any
/// lyrics the file carries. `warning` says why it was not transcribed when
/// that is not simply that it is music.
fn music_text(name: &str, probed: &Probed, format: DocFormat, warning: Option<String>) -> DocText {
    let mut text = DocText::new(format);
    text.meta = probed.meta.clone();
    let title = one_line(&probed.meta.title);
    let title = if title.is_empty() { stem(name).to_string() } else { title };
    text.blocks.push(DocBlock {
        kind: DocBlockKind::Heading,
        level: 1,
        html: escape(&title),
        text: title,
        ..DocBlock::default()
    });

    let year = probed.meta.published.get(..4).filter(|y| y.chars().all(|c| c.is_ascii_digit()));
    let parts = [
        probed.meta.authors.join(", "),
        probed.facts.album.clone(),
        year.unwrap_or_default().to_string(),
        probed.facts.genre.clone(),
    ];
    let line = parts
        .iter()
        .map(|p| one_line(p))
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    if !line.is_empty() {
        text.blocks.push(plain(line));
    }
    let lyrics: Vec<String> = probed
        .lyrics
        .split("\n\n")
        .map(|stanza| {
            stanza.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
        })
        .filter(|stanza| !stanza.is_empty())
        .collect();
    let has_lyrics = !lyrics.is_empty();
    text.blocks.extend(lyrics.into_iter().map(plain));

    text.warnings.extend(warning);
    let source =
        if has_lyrics { "The tags and lyrics in the file" } else { "The tags in the file" };
    text.media = Some(facts_of(probed, source, true, 0));
    finish(&mut text);
    text
}

/// A paragraph with no time: music has none. Lines keep their breaks in the
/// text; the page puts them back as `<br>`.
fn plain(text: String) -> DocBlock {
    DocBlock {
        kind: DocBlockKind::Paragraph,
        html: escape(&text).replace('\n', "<br>"),
        text,
        ..DocBlock::default()
    }
}

/// A Feed transcript file's Markdown (`[hh:mm:ss] words` paragraphs) as the
/// timed text of the recording it transcribes, with the recording's
/// probe for its facts when there is one: no transcriber needed.
pub fn from_transcript_markdown(markdown: &str, probed: Option<&Probed>) -> DocText {
    let none = Probed::default();
    let probed = probed.unwrap_or(&none);
    let said: Vec<TimedText> = parse_markdown(markdown)
        .into_iter()
        .map(|mut t| {
            // The speaker's name is part of what was said, for the search.
            if let Some(who) = t.speaker.take().map(|s| one_line(&s)).filter(|s| !s.is_empty()) {
                t.text = format!("{who}: {}", t.text);
            }
            t
        })
        .filter(|t| !t.text.trim().is_empty())
        .collect();
    let mut text = assemble(&said, &probed.chapters, probed, "The Feed's transcript", None);
    if probed.facts.duration_ms.is_none()
        && let Some(media) = text.media.as_mut()
    {
        media.done_ms = said.last().map_or(0, |t| t.start_ms);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::SAMPLE_RATE;
    use crate::speech::transcribe::{Limits, RawSegment, SpeechChunk, Transcriber};
    use futures::future::BoxFuture;
    use jatayu_core::documents::DocMeta;
    use std::sync::Mutex;

    fn said(start_ms: u64, end_ms: u64, text: &str) -> TimedText {
        TimedText { start_ms, end_ms, text: text.into(), speaker: None }
    }

    fn chapter(start_ms: u64, title: &str) -> Chapter {
        Chapter { start_ms, title: title.into() }
    }

    fn probed(duration_ms: Option<u64>) -> Probed {
        Probed {
            facts: MediaFacts { duration_ms, ..MediaFacts::default() },
            audible: true,
            ..Probed::default()
        }
    }

    // ── Assembling ───────────────────────────────────────────────────────

    #[test]
    fn a_transcript_is_timed_paragraphs_with_a_heading_at_each_chapter() {
        let mut p = probed(Some(300_000));
        p.meta = DocMeta { title: "Great Expectations".into(), ..DocMeta::default() };
        let text = assemble(
            &[
                said(0, 50_000, "Call me Pip."),
                said(60_000, 110_000, "Then came the marshes."),
                said(130_000, 190_000, "Years passed."),
            ],
            // Out of order, one with no title and one with markup in it.
            &[chapter(120_000, "<b>Part two</b>"), chapter(0, "Chapter 1"), chapter(250_000, "  ")],
            &p,
            "Transcribed by Test",
            None,
        );
        assert_eq!(text.format, DocFormat::Audio);
        let shape: Vec<(DocBlockKind, Option<u64>, &str)> =
            text.blocks.iter().map(|b| (b.kind, b.at_ms, b.text.as_str())).collect();
        assert_eq!(
            shape,
            [
                (DocBlockKind::Heading, Some(0), "Chapter 1"),
                (DocBlockKind::Paragraph, Some(0), "Call me Pip."),
                (DocBlockKind::Paragraph, Some(60_000), "Then came the marshes."),
                (DocBlockKind::Heading, Some(120_000), "<b>Part two</b>"),
                (DocBlockKind::Paragraph, Some(130_000), "Years passed."),
                // A chapter after the last words still has its heading.
                (DocBlockKind::Heading, Some(250_000), "Chapter 3"),
            ]
        );
        assert_eq!(
            text.blocks[3].html, "&lt;b&gt;Part two&lt;/b&gt;",
            "somebody else's markup is text"
        );
        assert_eq!(
            text.sections.iter().map(|s| s.at_ms).collect::<Vec<_>>(),
            [Some(0), Some(120_000), Some(250_000)]
        );
        assert_eq!(text.chapters.len(), 1);
        assert_eq!(text.chapters[0].blocks as usize, text.blocks.len());
        assert!(text.pages >= 1);
        assert_eq!(text.meta.title, "Great Expectations");
        let media = text.media.unwrap();
        assert!(media.complete);
        assert_eq!(media.source, "Transcribed by Test");
        assert_eq!(media.duration_ms, Some(300_000));
    }

    #[test]
    fn a_film_is_video_and_words_are_escaped() {
        let mut p = probed(None);
        p.facts.kind = ContentKind::Video;
        let text = assemble(&[said(1_000, 2_000, "a < b & \"c\"")], &[], &p, "x", None);
        assert_eq!(text.format, DocFormat::Video);
        assert_eq!(text.blocks[0].html, "a &lt; b &amp; &quot;c&quot;");
        assert_eq!(text.blocks[0].text, "a < b & \"c\"");
        // With no duration, it is as long as it was heard.
        assert_eq!(text.media.unwrap().done_ms, 2_000);
    }

    #[test]
    fn a_text_saved_partway_is_marked_and_leaves_out_chapters_not_reached() {
        let p = probed(Some(3_600_000));
        let text = assemble(
            &[said(0, 50_000, "Hello.")],
            &[chapter(0, "One"), chapter(900_000, "Two")],
            &p,
            "x",
            Some(600_000),
        );
        assert_eq!(text.blocks.iter().filter(|b| b.kind == DocBlockKind::Heading).count(), 1);
        let media = text.media.unwrap();
        assert!(!media.complete);
        assert_eq!(media.done_ms, 600_000);
        assert!(text.warnings[0].contains("first 10:00 of 1:00:00"), "{:?}", text.warnings);
    }

    // ── Carrying on ──────────────────────────────────────────────────────

    #[test]
    fn a_text_saved_partway_is_carried_on_from_where_it_got_to() {
        let p = probed(Some(3_600_000));
        let partway = assemble(
            &[said(0, 59_000, "First."), said(61_000, 120_000, "Second.")],
            &[chapter(0, "One")],
            &p,
            "x",
            Some(125_000),
        );
        let (kept, from) = resumed(Some(&partway));
        assert_eq!(from, 125_000);
        // Paragraphs only: the heading is made again from the chapters.
        assert_eq!(
            kept.iter().map(|t| (t.start_ms, t.end_ms, t.text.as_str())).collect::<Vec<_>>(),
            [(0, 61_000, "First."), (61_000, 125_000, "Second.")]
        );

        let whole = assemble(&[said(0, 1, "x")], &[], &p, "x", None);
        assert_eq!(resumed(Some(&whole)), (Vec::new(), 0), "a whole text is not carried on");
        assert_eq!(resumed(None), (Vec::new(), 0));
    }

    // ── Music ────────────────────────────────────────────────────────────

    #[test]
    fn little_speech_for_the_time_is_music_and_a_podcast_is_not() {
        let talk: Vec<TimedText> =
            (0..10).map(|i| said(i * 60_000, 0, &"word ".repeat(120))).collect();
        assert!(!looks_like_music(&talk, 600_000));
        let song = vec![said(5_000, 9_000, "la la la la"), said(80_000, 90_000, "oh oh oh")];
        assert!(looks_like_music(&song, 600_000));
        assert!(looks_like_music(&[], 600_000));
    }

    #[test]
    fn the_guard_judges_once_a_recording_that_is_long_enough_and_not_asked_for() {
        let mut long = Guard::new(Some(3_600_000), true);
        assert!(!long.judges_at(599_000));
        assert!(long.judges_at(600_000));
        assert!(!long.judges_at(700_000), "once");
        // A short one is judged on all of it.
        let mut short = Guard::new(Some(300_000), true);
        assert!(short.judges_at(300_000));
        // Too short, asked for by name, or carried on: never.
        assert!(!Guard::new(Some(100_000), true).pending());
        assert!(!Guard::new(Some(3_600_000), false).pending());
        // Judged already: nothing pending at the end.
        let mut done = Guard::new(Some(300_000), true);
        done.judges_at(300_000);
        assert!(!done.pending());
        assert!(Guard::new(Some(300_000), true).pending());
    }

    #[test]
    fn music_reads_as_its_tags_and_lyrics_without_times() {
        let mut p = probed(Some(200_000));
        p.facts.kind = ContentKind::Music;
        p.facts.album = "Abbey Road".into();
        p.facts.genre = "Rock".into();
        p.meta = DocMeta {
            title: "Come Together".into(),
            authors: vec!["The Beatles".into()],
            published: "1969-09-26".into(),
            ..DocMeta::default()
        };
        p.lyrics = "Here come old flat top\nHe come groovin' up\n\nOne thing I can tell you".into();
        let text = music_text("01.mp3", &p, format_of(&p), None);
        let blocks: Vec<&str> = text.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            blocks,
            [
                "Come Together",
                "The Beatles \u{b7} Abbey Road \u{b7} 1969 \u{b7} Rock",
                "Here come old flat top\nHe come groovin' up",
                "One thing I can tell you",
            ]
        );
        assert!(text.blocks.iter().all(|b| b.at_ms.is_none()));
        let media = text.media.unwrap();
        assert_eq!(media.source, "The tags and lyrics in the file");
        assert!(media.complete);

        // With nothing tagged it is still found by its name.
        let bare = music_text(
            "Some Song.flac",
            &probed(None),
            format_of(&probed(None)),
            Some("why".into()),
        );
        assert_eq!(bare.blocks.len(), 1);
        assert_eq!(bare.blocks[0].text, "Some Song");
        assert_eq!(bare.warnings, ["why"]);
    }

    #[test]
    fn a_film_taken_for_music_is_still_a_video() {
        let mut film = probed(Some(7_200_000));
        film.facts.kind = ContentKind::Video;
        let format = format_of(&film);
        let mut as_music = film.clone();
        as_music.facts.kind = ContentKind::Music;
        let text = music_text("Film.mkv", &as_music, format, Some("why".into()));
        assert_eq!(text.format, DocFormat::Video);
    }

    // ── The Feed's transcript ────────────────────────────────────────────

    #[test]
    fn a_feed_transcript_is_the_same_text_as_a_listened_one() {
        let md = "# Episode 4\n\nThe Show \u{b7} 2026-11-02 \u{b7} Recognised\n\n\
                  [00:00:00] Welcome to the show.\n\n[00:01:05] **Ann:** And here is Ann.\n\n\
                  A second paragraph of hers.\n";
        let p = probed(Some(130_000));
        let text = from_transcript_markdown(md, Some(&p));
        let shape: Vec<(Option<u64>, &str)> =
            text.blocks.iter().map(|b| (b.at_ms, b.text.as_str())).collect();
        assert_eq!(shape[0], (Some(0), "Welcome to the show."));
        assert_eq!(shape[1].0, Some(65_000));
        assert!(shape[1].1.starts_with("Ann: And here is Ann."), "{shape:?}");
        assert_eq!(text.media.as_ref().unwrap().source, "The Feed's transcript");
        assert!(text.media.as_ref().unwrap().complete);
        assert_eq!(text.media.unwrap().duration_ms, Some(130_000));
        // And without a probe it is still a recording's text.
        assert_eq!(from_transcript_markdown(md, None).format, DocFormat::Audio);
        assert!(from_transcript_markdown("", None).blocks.is_empty());
    }

    // ── Listening ────────────────────────────────────────────────────────

    /// A recogniser that says forty words for every request.
    struct Talker {
        seen: Mutex<Vec<u64>>,
        words: usize,
    }

    impl Transcriber for Arc<Talker> {
        fn limits(&self) -> Limits {
            Limits { max_bytes: 2_000_000_000, max_seconds: 3_600 }
        }

        fn diarises(&self) -> bool {
            false
        }

        fn transcribe<'a>(
            &'a self,
            chunk: &'a SpeechChunk,
            _hints: &'a Hints,
        ) -> BoxFuture<'a, CommandResult<Vec<RawSegment>>> {
            Box::pin(async move {
                self.seen.lock().unwrap().push(chunk.duration_ms());
                Ok(vec![RawSegment {
                    start_ms: 0,
                    end_ms: chunk.duration_ms(),
                    text: "word ".repeat(self.words),
                    speaker_hint: None,
                    no_speech_prob: None,
                    avg_logprob: None,
                }])
            })
        }
    }

    fn hearing(talker: &Arc<Talker>) -> Arc<Hearing> {
        Arc::new(Hearing {
            transcriber: Box::new(talker.clone()),
            language: None,
            label: "Test recogniser".into(),
            detect: Box::new(|| None),
        })
    }

    fn recording(dir: &tempfile::TempDir, seconds: usize) -> std::path::PathBuf {
        let samples: Vec<i16> = (0..seconds * SAMPLE_RATE as usize)
            .map(|i| if i % 2 == 0 { 5_000 } else { -5_000 })
            .collect();
        let path = dir.path().join("talk.wav");
        std::fs::write(&path, crate::speech::wav::encode(&samples, SAMPLE_RATE)).unwrap();
        path
    }

    async fn listen_to(
        talker: &Arc<Talker>,
        path: &Path,
        p: &Probed,
        resume: Option<DocText>,
        asked: bool,
        every_ms: u64,
    ) -> (CommandResult<DocText>, Vec<DocText>) {
        let saved = Mutex::new(Vec::new());
        let done = run(
            &hearing(talker),
            path,
            "talk.wav",
            p,
            resume,
            asked,
            &Progress::default(),
            &|text| saved.lock().unwrap().push(text.clone()),
            &AtomicBool::new(false),
            every_ms,
        )
        .await;
        (done, saved.into_inner().unwrap())
    }

    #[tokio::test]
    async fn a_recording_is_listened_to_and_saved_partway_as_it_goes() {
        let dir = tempfile::tempdir().unwrap();
        let path = recording(&dir, 60);
        let talker = Arc::new(Talker { seen: Mutex::new(Vec::new()), words: 40 });
        let p = probed(Some(60_000));
        let (done, saved) = listen_to(&talker, &path, &p, None, false, 20_000).await;
        let text = done.unwrap();
        assert_eq!(*talker.seen.lock().unwrap(), [25_000, 25_000, 10_000]);
        let at: Vec<Option<u64>> = text.blocks.iter().map(|b| b.at_ms).collect();
        assert_eq!(at, [Some(0)], "a minute of speech is one paragraph");
        assert!(text.media.as_ref().unwrap().complete);
        assert!(text.warnings.is_empty());
        // Saved after the first two requests, each time with where it got to.
        let reached: Vec<u64> = saved.iter().map(|t| t.media.as_ref().unwrap().done_ms).collect();
        assert_eq!(reached, [25_000, 50_000]);
        assert!(saved.iter().all(|t| !t.media.as_ref().unwrap().complete));
    }

    #[tokio::test]
    async fn a_listening_carries_on_from_a_text_saved_partway() {
        let dir = tempfile::tempdir().unwrap();
        let path = recording(&dir, 60);
        let talker = Arc::new(Talker { seen: Mutex::new(Vec::new()), words: 40 });
        let p = probed(Some(60_000));
        let partway = assemble(&[said(0, 25_000, "Earlier words.")], &[], &p, "x", Some(25_000));
        let (done, _) = listen_to(&talker, &path, &p, Some(partway), false, CHECKPOINT_MS).await;
        let text = done.unwrap();
        // The first 25 s were not listened to again: 35 s of sound, in two requests.
        assert_eq!(*talker.seen.lock().unwrap(), [25_000, 10_000]);
        let words: Vec<(Option<u64>, bool)> =
            text.blocks.iter().map(|b| (b.at_ms, b.text.starts_with("Earlier"))).collect();
        assert_eq!(words, [(Some(0), true), (Some(25_000), false)]);
        assert!(text.media.unwrap().complete);
    }

    #[tokio::test]
    async fn a_long_recording_with_hardly_any_words_is_kept_as_music_unless_asked() {
        let dir = tempfile::tempdir().unwrap();
        let path = recording(&dir, 200);
        let p = probed(Some(200_000));

        let talker = Arc::new(Talker { seen: Mutex::new(Vec::new()), words: 2 });
        let (done, _) = listen_to(&talker, &path, &p, None, false, CHECKPOINT_MS).await;
        let text = done.unwrap();
        assert_eq!(text.media.as_ref().unwrap().kind, ContentKind::Music);
        assert!(text.warnings[0].contains("taken for music"), "{:?}", text.warnings);
        assert_eq!(text.blocks[0].text, "talk", "named for its file, its words are not kept");
        assert!(text.blocks.iter().all(|b| b.at_ms.is_none()));

        // Asked for by name, it is transcribed whatever it sounds like.
        let talker = Arc::new(Talker { seen: Mutex::new(Vec::new()), words: 2 });
        let (done, _) = listen_to(&talker, &path, &p, None, true, CHECKPOINT_MS).await;
        let text = done.unwrap();
        assert_eq!(text.media.as_ref().unwrap().kind, ContentKind::Recording);
        assert!(text.blocks[0].at_ms.is_some());
    }

    #[tokio::test]
    async fn a_short_recording_is_never_taken_for_music() {
        let dir = tempfile::tempdir().unwrap();
        let path = recording(&dir, 60);
        let talker = Arc::new(Talker { seen: Mutex::new(Vec::new()), words: 1 });
        let (done, _) =
            listen_to(&talker, &path, &probed(Some(60_000)), None, false, CHECKPOINT_MS).await;
        assert_eq!(done.unwrap().media.unwrap().kind, ContentKind::Recording);
    }

    #[tokio::test]
    async fn a_recording_nobody_can_hear_is_refused_in_a_sentence() {
        let talker = Arc::new(Talker { seen: Mutex::new(Vec::new()), words: 1 });
        let mut p = probed(None);
        p.audible = false;
        let (done, _) = listen_to(&talker, Path::new("/nowhere.mp3"), &p, None, false, 1).await;
        assert_eq!(done.unwrap_err().code, codes::UNREADABLE);
    }

    #[test]
    fn no_transcriber_is_blocked_with_where_to_choose_one() {
        let e = no_transcriber(CommandError::new(codes::INVALID, "This cannot be transcribed: x."));
        assert_eq!(e.code, codes::UNSUPPORTED);
        assert_eq!(
            e.message,
            "Choose a transcriber in Settings \u{2192} Models to transcribe recordings."
        );
        let other = no_transcriber(CommandError::new(codes::NETWORK, "down"));
        assert_eq!(other.code, codes::NETWORK);
    }

    #[test]
    fn what_the_recogniser_is_told_to_expect_comes_from_the_tags_and_chapters() {
        let mut p = probed(None);
        p.meta.title = "  Moby\n Dick ".into();
        p.meta.authors = vec!["Herman Melville".into()];
        p.facts.album = "Classics".into();
        p.chapters = vec![chapter(0, "Loomings"), chapter(1, "The Pequod")];
        let words = words_of("x.m4b", &p);
        assert_eq!(words.title, "Classics. Moby Dick");
        assert_eq!(words.names, ["Herman Melville"]);
        assert_eq!(words_of("My Talk.mp3", &probed(None)).title, "My Talk");
    }
}
