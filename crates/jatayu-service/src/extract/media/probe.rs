//! What a recording or a film is, from its file alone: its tags, how long it
//! is, its chapters and cover, and a guess at what kind of thing it is
//! (music, a podcast, an audiobook, a recording, a film). Cheap: no
//! transcriber, and the sound itself is not decoded beyond its headers.

use std::io::{Read, Seek};
use std::path::Path;

use jatayu_core::documents::{ContentKind, DocMeta, MediaFacts};
use symphonia::core::codecs::CODEC_TYPE_NULL;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{
    Limit, MetadataOptions, MetadataRevision, StandardTagKey, StandardVisualKey, Value,
};
use symphonia::core::probe::Hint;

use super::chapters::{self, Chapter};
use crate::error::{CommandError, CommandResult, codes};
use crate::speech::decode;

/// The largest cover kept, in bytes.
const MAX_COVER: usize = 8 * 1024 * 1024;

/// The most lyrics kept, in characters.
const MAX_LYRICS: usize = 200_000;

/// The longest description (a comment tag) kept, in characters.
const MAX_DESCRIPTION: usize = 4_000;

/// The longest any other tag's text is kept, in characters.
const MAX_TAG: usize = 500;

/// What [`probe`] found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probed {
    /// The kind, as guessed ([`MediaFacts::kind`]), how long, the album,
    /// track and genre. `source`, `complete`, `done_ms` and the picture
    /// fields are left for the listener.
    pub facts: MediaFacts,
    /// Title, authors (the artist, or the book's author), published (the
    /// year or date tagged), description (a comment), language, as tagged.
    pub meta: DocMeta,
    /// Its chapters, in order, from the file's own markers.
    pub chapters: Vec<Chapter>,
    /// Unsynchronised lyrics the file carries, if any.
    pub lyrics: String,
    /// The front cover picture the file carries, as its bytes.
    pub cover: Option<Vec<u8>>,
    /// Whether it has a sound track this build can decode.
    pub audible: bool,
    /// The album artist alone, which [`DocMeta::authors`] folds in after
    /// the track's artists: who an album is by.
    pub album_artist: String,
    /// The disc a track is on, from 1.
    pub disc: Option<u32>,
    /// What a TV show's episode says of itself, as an MP4 tags it: the
    /// show's name, its season and episode, the episode's own title and the
    /// network.
    pub show: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: String,
    pub network: String,
}

/// Where a file sits, for [`probe`]'s guess: its name and the folder path
/// it is in, relative to the files folder ("Audiobooks/Dickens").
#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub name: &'a str,
    pub folder: &'a str,
    /// Whether it is a film (the catalog's kind), so it is never music.
    pub film: bool,
}

/// Read what `path`'s file says about itself. Blocking. Refuses, in a
/// sentence, only a file that cannot be opened as a recording or a film at
/// all.
pub fn probe(path: &Path, placed: Placed<'_>) -> CommandResult<Probed> {
    // Somebody else's bytes through somebody else's parsers: a panic is a
    // file that says nothing, not a dead worker.
    crate::files::meta::guarded(|| read(path, placed)).unwrap_or_else(|| {
        Err(CommandError::new(
            codes::UNREADABLE,
            "This recording could not be read: it is damaged.",
        ))
    })
}

fn read(path: &Path, placed: Placed<'_>) -> CommandResult<Probed> {
    let file = std::fs::File::open(path).map_err(|e| {
        let (code, why) = match e.kind() {
            std::io::ErrorKind::NotFound => (codes::NOT_FOUND, "it is not there".to_string()),
            _ => (codes::IO, e.to_string()),
        };
        CommandError::new(code, format!("This recording could not be opened: {why}."))
    })?;
    // The first bytes say whether it is an MP4 or has an ID3 tag, which is
    // worth knowing before reading the rest for them.
    let mut file = file;
    let mut head = [0u8; 12];
    let head_len = file.read(&mut head).unwrap_or(0);
    let head = &head[..head_len];
    file.rewind().map_err(|e| {
        CommandError::new(codes::IO, format!("This recording could not be opened: {e}."))
    })?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let options = MetadataOptions {
        limit_metadata_bytes: Limit::Maximum(2 * 1024 * 1024),
        limit_visual_bytes: Limit::Maximum(MAX_COVER),
    };
    let mut probed = symphonia::default::get_probe()
        .format(&hint, source, &FormatOptions::default(), &options)
        .map_err(|e| decode::unreadable(&e))?;

    // Every revision: the probe's (an ID3v2 tag in front of the stream) and
    // the format reader's own (MP4's `ilst`, Vorbis comments, RIFF INFO).
    let mut revisions: Vec<MetadataRevision> = Vec::new();
    if let Some(mut log) = probed.metadata.get() {
        loop {
            revisions.extend(log.current().cloned());
            if log.is_latest() || log.pop().is_none() {
                break;
            }
        }
    }
    let mut inside = probed.format.metadata();
    loop {
        revisions.extend(inside.current().cloned());
        if inside.is_latest() || inside.pop().is_none() {
            break;
        }
    }

    let mut tags = Tags::default();
    for revision in &revisions {
        tags.add(revision);
    }

    let mut audible = false;
    // How long it is: its sound's length when it has sound, else the longest
    // track's. An MP4's chapter track is a track too, and one written badly
    // claims hours for a three-minute clip -- which would make the clip a
    // feature film to the catalogue and a long book to the queue.
    let (mut sound_ms, mut any_ms): (Option<u64>, Option<u64>) = (None, None);
    for track in probed.format.tracks() {
        let params = &track.codec_params;
        let ms = decode::track_millis(params);
        any_ms = any_ms.max(ms);
        let sound = params.sample_rate.is_some() || params.channels.is_some();
        if sound {
            sound_ms = sound_ms.max(ms);
        }
        audible |= params.codec != CODEC_TYPE_NULL && sound && decode::can_decode(params.codec);
    }
    let duration_ms = sound_ms.or(any_ms);

    // What symphonia drops: MP4's `stik` and chapters, ID3's `CHAP` and
    // `PCST`, Vorbis comments' `CHAPTERnnn`.
    let (mut stik, mut podcast, mut found) = (None, false, Vec::new());
    if head.get(4..8) == Some(b"ftyp") {
        let marks = chapters::read_mp4(path);
        (stik, podcast, found) = (marks.stik, marks.podcast, marks.chapters);
    }
    if found.is_empty() && head.starts_with(b"ID3") {
        let marks = chapters::read_id3(path);
        podcast |= marks.podcast;
        found = marks.chapters;
    }
    if found.is_empty() {
        found = chapters::from_vorbis(tags.raw.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    }
    // A chapter past the end of the recording is a lie about it, or about
    // the units it counts in.
    if let Some(total) = duration_ms {
        found.retain(|c| c.start_ms <= total);
    }

    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let kind = kind_of(&Clues {
        film: placed.film,
        stik,
        podcast,
        extension,
        genre: &tags.genre,
        folder: placed.folder,
        chapters: found.len(),
        duration_ms,
        track: tags.track,
        album: &tags.album,
        artist: tags.authors.first().map_or("", String::as_str),
    });

    Ok(Probed {
        facts: MediaFacts {
            kind,
            duration_ms,
            album: tags.album,
            track: tags.track,
            genre: tags.genre,
            ..MediaFacts::default()
        },
        meta: DocMeta {
            title: tags.title,
            authors: tags.authors,
            language: tags.language,
            published: tags.published,
            description: tags.description,
            ..DocMeta::default()
        },
        chapters: found,
        lyrics: tags.lyrics,
        cover: tags.cover,
        audible,
        album_artist: tags.album_artist,
        disc: tags.disc,
        show: tags.show,
        season: tags.season,
        episode: tags.episode,
        episode_title: tags.episode_title,
        network: tags.network,
    })
}

/// The tags of every revision, folded into one answer: where two revisions
/// disagree the newer wins.
#[derive(Default)]
struct Tags {
    title: String,
    authors: Vec<String>,
    album: String,
    genre: String,
    track: Option<u32>,
    album_artist: String,
    disc: Option<u32>,
    show: String,
    season: Option<u32>,
    episode: Option<u32>,
    episode_title: String,
    network: String,
    published: String,
    description: String,
    language: String,
    lyrics: String,
    cover: Option<Vec<u8>>,
    /// Every tag, key and text, as the file spelled them.
    raw: Vec<(String, String)>,
}

impl Tags {
    fn add(&mut self, revision: &MetadataRevision) {
        let (mut artists, mut album_artists) = (Vec::new(), Vec::new());
        let mut lyrics = Vec::new();
        let (mut date, mut release, mut original) = (String::new(), String::new(), String::new());
        let (mut describe, mut comment) = (String::new(), String::new());
        for tag in revision.tags() {
            let text = match &tag.value {
                Value::String(s) => s.clone(),
                Value::UnsignedInt(n) => n.to_string(),
                Value::SignedInt(n) => n.to_string(),
                _ => continue,
            };
            if self.raw.len() < 4_000 {
                self.raw.push((tag.key.clone(), text.clone()));
            }
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) => set(&mut self.title, &text, MAX_TAG),
                Some(StandardTagKey::Artist) => artists.push(tidy(&text, MAX_TAG)),
                Some(StandardTagKey::AlbumArtist) => album_artists.push(tidy(&text, MAX_TAG)),
                Some(StandardTagKey::Album) => set(&mut self.album, &text, MAX_TAG),
                Some(StandardTagKey::Genre) => set(&mut self.genre, &text, MAX_TAG),
                Some(StandardTagKey::Date) => set(&mut date, &text, MAX_TAG),
                Some(StandardTagKey::ReleaseDate) => set(&mut release, &text, MAX_TAG),
                Some(StandardTagKey::OriginalDate) => set(&mut original, &text, MAX_TAG),
                Some(StandardTagKey::TrackNumber) => {
                    self.track = leading_number(&text).or(self.track);
                }
                Some(StandardTagKey::DiscNumber) => {
                    self.disc = leading_number(&text).or(self.disc);
                }
                Some(StandardTagKey::TvShowTitle) => set(&mut self.show, &text, MAX_TAG),
                Some(StandardTagKey::TvSeason) => {
                    self.season = leading_number(&text).or(self.season);
                }
                Some(StandardTagKey::TvEpisode) => {
                    self.episode = leading_number(&text).or(self.episode);
                }
                Some(StandardTagKey::TvEpisodeTitle) => {
                    set(&mut self.episode_title, &text, MAX_TAG);
                }
                Some(StandardTagKey::TvNetwork) => set(&mut self.network, &text, MAX_TAG),
                Some(StandardTagKey::Description) => set(&mut describe, &text, MAX_DESCRIPTION),
                Some(StandardTagKey::Comment) => set(&mut comment, &text, MAX_DESCRIPTION),
                Some(StandardTagKey::Language) => set(&mut self.language, &text, 35),
                Some(StandardTagKey::Lyrics) => lyrics.push(text),
                _ => {}
            }
        }
        // Artist first, then the album artist: a book's narrator and its
        // author, a track's performer and the act the album is under.
        let album_artist = album_artists.iter().find(|a| !a.is_empty()).cloned();
        let people: Vec<String> = artists.into_iter().chain(album_artists).collect();
        let mut authors: Vec<String> = Vec::new();
        for person in people.into_iter().filter(|p| !p.is_empty()) {
            if !authors.iter().any(|a| a.eq_ignore_ascii_case(&person)) {
                authors.push(person);
            }
        }
        if !authors.is_empty() {
            self.authors = authors;
        }
        if let Some(by) = album_artist {
            self.album_artist = by;
        }
        for date in [date, release, original] {
            if !date.is_empty() {
                self.published = date;
                break;
            }
        }
        for words in [describe, comment] {
            if !words.is_empty() {
                self.description = words;
                break;
            }
        }
        if !lyrics.is_empty() {
            let joined = lyrics.join("\n");
            self.lyrics = joined.chars().take(MAX_LYRICS).collect();
        }
        let picture = revision
            .visuals()
            .iter()
            .filter(|v| v.media_type.starts_with("image/") && v.data.len() <= MAX_COVER)
            .min_by_key(|v| v.usage != Some(StandardVisualKey::FrontCover));
        if let Some(picture) = picture {
            self.cover = Some(picture.data.to_vec());
        }
    }
}

/// Replace `into` with `text`, tidied, unless that leaves it empty.
fn set(into: &mut String, text: &str, limit: usize) {
    let text = tidy(text, limit);
    if !text.is_empty() {
        *into = text;
    }
}

/// Somebody's tag text with control characters and runs of white space
/// folded to single spaces (a description's paragraph breaks stay), and cut
/// to `limit` characters.
fn tidy(text: &str, limit: usize) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            line.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    lines.join("\n").trim().chars().take(limit).collect()
}

/// `3` from "3", "3/12" or "03".
fn leading_number(text: &str) -> Option<u32> {
    let digits: String = text.trim().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|n| *n > 0)
}

/// Everything [`kind_of`] goes by.
#[derive(Debug, Clone, Copy)]
pub struct Clues<'a> {
    pub film: bool,
    /// MP4's `stik`.
    pub stik: Option<u8>,
    /// MP4's `pcst` or ID3's `PCST`.
    pub podcast: bool,
    /// The file's extension, as named.
    pub extension: &'a str,
    pub genre: &'a str,
    /// The folder it is in, relative to the files folder.
    pub folder: &'a str,
    pub chapters: usize,
    pub duration_ms: Option<u64>,
    pub track: Option<u32>,
    pub album: &'a str,
    pub artist: &'a str,
}

/// What kind of recording this is, from what it says and where it sits. The
/// file's own word comes first (a film, iTunes' kind, `.m4b`), then the genre
/// and the folder it is kept in, then the shape of it: long and in chapters
/// is a book, short and tracked is a song, and anything else is somebody
/// speaking.
pub fn kind_of(clues: &Clues<'_>) -> ContentKind {
    if clues.film {
        return ContentKind::Video;
    }
    match clues.stik {
        Some(2) => return ContentKind::Audiobook,
        Some(21) => return ContentKind::Podcast,
        Some(1) => return ContentKind::Music,
        Some(6 | 9 | 10) => return ContentKind::Video,
        _ => {}
    }
    if clues.podcast {
        return ContentKind::Podcast;
    }
    if matches!(clues.extension.to_ascii_lowercase().as_str(), "m4b" | "aax") {
        return ContentKind::Audiobook;
    }
    let genre = words(clues.genre);
    if mentions(&genre, &["audiobook", "audiobooks", "audio book", "audio books"])
        || mentions(&genre, &["spoken word", "speech", "books"])
    {
        return ContentKind::Audiobook;
    }
    if mentions(&genre, &["podcast", "podcasts"]) {
        return ContentKind::Podcast;
    }
    // A show names itself: "Lex Fridman Podcast", "The Daily Podcast".
    if mentions(&words(clues.album), &["podcast", "podcasts"]) {
        return ContentKind::Podcast;
    }
    // The folder nearest the file speaks first: Music/Podcasts is podcasts.
    for part in clues.folder.rsplit(['/', '\\']) {
        let part = words(part);
        if mentions(&part, &["audiobooks", "audiobook", "audio books", "audio book"]) {
            return ContentKind::Audiobook;
        }
        if mentions(&part, &["podcasts", "podcast"]) {
            return ContentKind::Podcast;
        }
        if mentions(&part, &["music", "songs", "song", "albums", "album", "itunes"]) {
            return ContentKind::Music;
        }
        if mentions(
            &part,
            &[
                "voice memos",
                "voice memo",
                "recordings",
                "recording",
                "memos",
                "memo",
                "lectures",
                "lecture",
                "meetings",
                "meeting",
                "calls",
                "call",
            ],
        ) {
            return ContentKind::Recording;
        }
    }
    let minutes = clues.duration_ms.map(|ms| ms / 60_000);
    if clues.chapters > 0 && minutes.is_some_and(|m| m > 30) {
        return ContentKind::Audiobook;
    }
    // Short and tracked is a song -- but never one with chapters (a song has
    // none), and an album and an artist alone are not enough: a show's
    // episode is tagged with both. A track number, or a genre as well, is.
    // What is left is listened to, and the music guard stops a song early.
    let tracked = clues.track.is_some()
        || (!clues.album.is_empty() && !clues.artist.is_empty() && !genre.trim().is_empty());
    if tracked && clues.chapters == 0 && minutes.is_some_and(|m| m < 15) {
        return ContentKind::Music;
    }
    ContentKind::Recording
}

/// Lower-case words of `text` with single spaces round them, so that a phrase
/// is found as words and "books" is not found in "notebooks".
fn words(text: &str) -> String {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    format!(" {} ", words.join(" "))
}

fn mentions(words: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| words.contains(&format!(" {p} ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clues() -> Clues<'static> {
        Clues {
            film: false,
            stik: None,
            podcast: false,
            extension: "mp3",
            genre: "",
            folder: "",
            chapters: 0,
            duration_ms: Some(5 * 60_000),
            track: None,
            album: "",
            artist: "",
        }
    }

    fn kind(with: impl FnOnce(&mut Clues<'static>)) -> ContentKind {
        let mut c = clues();
        with(&mut c);
        kind_of(&c)
    }

    #[test]
    fn a_film_is_a_film_whatever_it_says() {
        assert_eq!(
            kind(|c| {
                c.film = true;
                c.stik = Some(2);
                c.genre = "Audiobook";
            }),
            ContentKind::Video
        );
    }

    #[test]
    fn itunes_kind_marks_come_before_genre_and_folder() {
        let with = |stik, podcast, folder| {
            kind(|c| {
                c.stik = stik;
                c.podcast = podcast;
                c.folder = folder;
                c.genre = "Music";
            })
        };
        assert_eq!(with(Some(2), false, "Music"), ContentKind::Audiobook);
        assert_eq!(with(Some(21), false, ""), ContentKind::Podcast);
        assert_eq!(with(Some(1), false, "Podcasts"), ContentKind::Music);
        assert_eq!(with(Some(10), false, ""), ContentKind::Video);
        assert_eq!(with(None, true, "Music"), ContentKind::Podcast);
        assert_eq!(kind(|c| c.extension = "M4B"), ContentKind::Audiobook);
        assert_eq!(kind(|c| c.extension = "aax"), ContentKind::Audiobook);
    }

    #[test]
    fn genre_words_are_found_as_words() {
        let genre = |g: &'static str| kind(|c| c.genre = g);
        assert_eq!(genre("Audiobook"), ContentKind::Audiobook);
        assert_eq!(genre("Audio Book"), ContentKind::Audiobook);
        assert_eq!(genre("Spoken Word"), ContentKind::Audiobook);
        assert_eq!(genre("Speech"), ContentKind::Audiobook);
        assert_eq!(genre("Books & Spoken"), ContentKind::Audiobook);
        assert_eq!(genre("Tech Podcast"), ContentKind::Podcast);
        // "books" is not "notebooks", and a genre of music says nothing.
        assert_eq!(genre("Notebooks"), ContentKind::Recording);
        assert_eq!(genre("Jazz"), ContentKind::Recording);
    }

    #[test]
    fn the_folder_nearest_the_file_speaks_first() {
        let folder = |f: &'static str| kind(|c| c.folder = f);
        assert_eq!(folder("Audiobooks/Dickens"), ContentKind::Audiobook);
        assert_eq!(folder("Audio Books"), ContentKind::Audiobook);
        assert_eq!(folder("Music/Podcasts"), ContentKind::Podcast);
        assert_eq!(folder("Podcasts/Music"), ContentKind::Music);
        assert_eq!(folder("iTunes/Songs"), ContentKind::Music);
        assert_eq!(folder("Voice Memos"), ContentKind::Recording);
        assert_eq!(folder("Work/Lectures/Week 1"), ContentKind::Recording);
        assert_eq!(folder("Holiday"), ContentKind::Recording);
        // A long recording in a folder of memos is still a recording.
        assert_eq!(
            kind(|c| {
                c.folder = "Memos";
                c.chapters = 20;
                c.duration_ms = Some(10 * 3_600_000);
            }),
            ContentKind::Recording
        );
    }

    #[test]
    fn shape_decides_when_nothing_says() {
        // Long and in chapters: a book. Long and not: somebody speaking.
        let long = Some(2 * 3_600_000);
        assert_eq!(
            kind(|c| {
                c.chapters = 12;
                c.duration_ms = long;
            }),
            ContentKind::Audiobook
        );
        assert_eq!(kind(|c| c.duration_ms = long), ContentKind::Recording);
        // Short and tracked: a song.
        assert_eq!(kind(|c| c.track = Some(3)), ContentKind::Music);
        assert_eq!(
            kind(|c| {
                c.album = "Kind of Blue";
                c.artist = "Miles Davis";
                c.genre = "Jazz";
            }),
            ContentKind::Music
        );
        // An album and an artist alone are an episode as often as a song.
        assert_eq!(
            kind(|c| {
                c.album = "Kind of Blue";
                c.artist = "Miles Davis";
            }),
            ContentKind::Recording
        );
        assert_eq!(kind(|c| c.album = "Kind of Blue"), ContentKind::Recording);
        // A short clip of a show, tagged like one: the show's name says so,
        // and a song has no chapters.
        assert_eq!(
            kind(|c| {
                c.album = "Lex Fridman Podcast";
                c.artist = "Lex Fridman";
            }),
            ContentKind::Podcast
        );
        assert_eq!(
            kind(|c| {
                c.track = Some(4);
                c.chapters = 2;
            }),
            ContentKind::Recording
        );
        // Tracked but long is not a song; unknown length is not short.
        assert_eq!(
            kind(|c| {
                c.track = Some(1);
                c.duration_ms = long;
            }),
            ContentKind::Recording
        );
        assert_eq!(
            kind(|c| {
                c.track = Some(1);
                c.duration_ms = None;
            }),
            ContentKind::Recording
        );
    }

    /// A 16 kHz mono WAV, `seconds` long, with a RIFF INFO list.
    fn tagged_wav(seconds: usize, info: &[(&[u8; 4], &str)]) -> Vec<u8> {
        let data = vec![0u8; seconds * 16_000 * 2];
        let mut list = b"INFO".to_vec();
        for (id, text) in info {
            let mut body = text.as_bytes().to_vec();
            body.push(0);
            list.extend_from_slice(*id);
            list.extend_from_slice(&(body.len() as u32).to_le_bytes());
            let padded = body.len() % 2 == 1;
            list.extend_from_slice(&body);
            if padded {
                list.push(0);
            }
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&16_000u32.to_le_bytes());
        out.extend_from_slice(&32_000u32.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"LIST");
        out.extend_from_slice(&(list.len() as u32).to_le_bytes());
        out.extend_from_slice(&list);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        let size = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        out
    }

    fn placed<'a>(name: &'a str, folder: &'a str) -> Placed<'a> {
        Placed { name, folder, film: false }
    }

    #[test]
    fn a_tagged_wav_is_probed_for_its_tags_length_and_kind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("track.wav");
        std::fs::write(
            &path,
            tagged_wav(
                3,
                &[
                    (b"INAM", "Blue in Green"),
                    (b"IART", "Miles Davis"),
                    (b"IPRD", "Kind of Blue"),
                    (b"IGNR", "Jazz"),
                    (b"ICRD", "1959"),
                    (b"IPRT", "3/5"),
                    (b"ICMT", "Take\u{0007} one\n\nremastered"),
                ],
            ),
        )
        .unwrap();
        let probed = probe(&path, placed("track.wav", "Music/Jazz")).unwrap();
        assert_eq!(probed.meta.title, "Blue in Green");
        assert_eq!(probed.meta.authors, vec!["Miles Davis".to_string()]);
        assert_eq!(probed.meta.published, "1959");
        assert_eq!(probed.meta.description, "Take one\n\nremastered");
        assert_eq!(probed.facts.album, "Kind of Blue");
        assert_eq!(probed.facts.genre, "Jazz");
        assert_eq!(probed.facts.track, Some(3));
        assert_eq!(probed.facts.duration_ms, Some(3_000));
        assert_eq!(probed.facts.kind, ContentKind::Music);
        assert!(probed.audible);
        assert!(probed.chapters.is_empty() && probed.cover.is_none() && probed.lyrics.is_empty());
    }

    #[test]
    fn an_untagged_recording_is_a_recording_and_a_film_is_a_film() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.wav");
        std::fs::write(&path, tagged_wav(2, &[])).unwrap();
        let probed = probe(&path, placed("note.wav", "")).unwrap();
        assert_eq!(probed.facts.kind, ContentKind::Recording);
        assert_eq!(probed.facts.duration_ms, Some(2_000));
        let film = probe(&path, Placed { film: true, ..placed("note.wav", "") }).unwrap();
        assert_eq!(film.facts.kind, ContentKind::Video);
    }

    #[test]
    fn disc_season_and_episode_numbers_are_read_as_tagged() {
        // "2/3" is disc two of three; "0" and words are no number at all.
        assert_eq!(leading_number("2/3"), Some(2));
        assert_eq!(leading_number(" 07 "), Some(7));
        assert_eq!(leading_number("0"), None);
        assert_eq!(leading_number("Season 1"), None);
    }

    #[test]
    fn a_file_without_those_tags_leaves_the_new_fields_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("track.wav");
        std::fs::write(&path, tagged_wav(1, &[(b"INAM", "Song")])).unwrap();
        let probed = probe(&path, placed("track.wav", "")).unwrap();
        assert!(probed.album_artist.is_empty() && probed.show.is_empty());
        assert!(probed.disc.is_none() && probed.season.is_none() && probed.episode.is_none());
        assert!(probed.episode_title.is_empty() && probed.network.is_empty());
    }

    #[test]
    fn what_cannot_be_opened_is_refused_in_a_sentence() {
        let dir = tempfile::tempdir().unwrap();
        let gone = probe(&dir.path().join("gone.mp3"), placed("gone.mp3", "")).unwrap_err();
        assert_eq!(gone.code, codes::NOT_FOUND);
        let path = dir.path().join("page.mp3");
        std::fs::write(&path, b"<html>Sorry, no episode here.</html>").unwrap();
        let e = probe(&path, placed("page.mp3", "")).unwrap_err();
        assert_eq!(e.code, codes::UNREADABLE);
        assert!(e.message.starts_with("This recording could not be read: "), "{}", e.message);
    }
}
