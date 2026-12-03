//! A recording's chapters from its own markers: an MP4's (M4B's) chapter
//! track or Nero `chpl` box, an MP3's ID3 `CHAP` frames, Vorbis comments'
//! `CHAPTERnnn`. Each reader is best effort and bounded.
//!
//! Everything here is somebody else's bytes: a count or a size is never
//! believed past [`MAX_CHAPTERS`] or the sizes below, a box is only entered
//! by the fixed path this module walks (so there is no depth to run away
//! down), and a title is somebody else's words, cleaned of control
//! characters and cut to [`MAX_TITLE`] and never taken for anything but
//! text.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::files::meta::{be16, be32, be64, boxes, find, read_moov};

/// One chapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    pub start_ms: u64,
    /// As the file names it. Somebody else's words.
    pub title: String,
}

/// The most chapters kept: a book has hundreds, nothing real has this many.
pub const MAX_CHAPTERS: usize = 2_000;

/// The longest title kept, in characters.
const MAX_TITLE: usize = 200;

/// The largest chapter-title sample read from a text track, in bytes.
const MAX_SAMPLE: usize = 4_096;

/// The largest ID3 tag read: a book's tag carries its cover and sometimes a
/// picture for every chapter.
const MAX_ID3: u64 = 64 * 1024 * 1024;

/// The largest single ID3 frame looked inside, for `CHAP` and the flags.
/// A chapter's own sub-frames may carry a picture, which we pass over.
const MAX_FRAME: usize = 8 * 1024 * 1024;

/// What an MP4's own boxes say besides how it sounds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mp4Marks {
    pub chapters: Vec<Chapter>,
    /// iTunes' `stik`: 1 music, 2 audiobook, 6/9/10 video, 21 podcast.
    pub stik: Option<u8>,
    /// iTunes' `pcst`, set on a podcast episode.
    pub podcast: bool,
}

/// What an ID3v2 tag says that symphonia does not hand over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Id3Marks {
    pub chapters: Vec<Chapter>,
    /// The `PCST` (`PCS`) flag, set on a podcast episode.
    pub podcast: bool,
}

/// An MP4's or M4B's chapters and kind marks, read from the file at `path`.
/// Empty for a file that is not one.
pub fn read_mp4(path: &Path) -> Mp4Marks {
    let Ok(file) = File::open(path) else {
        return Mp4Marks::default();
    };
    let Ok(size) = file.metadata().map(|m| m.len()) else {
        return Mp4Marks::default();
    };
    let mut reader = BufReader::new(file);
    let Some(moov) = read_moov(&mut reader, size) else {
        return Mp4Marks::default();
    };
    from_moov(&moov, &mut |at, len| {
        reader.seek(SeekFrom::Start(at)).ok()?;
        let mut sample = vec![0u8; len];
        reader.read_exact(&mut sample).ok()?;
        Some(sample)
    })
}

/// The ID3v2 tag at the start of `path`, as far as chapters and the podcast
/// flag go. Empty when there is none.
pub fn read_id3(path: &Path) -> Id3Marks {
    let Ok(mut file) = File::open(path) else {
        return Id3Marks::default();
    };
    let mut header = [0u8; 10];
    if file.read_exact(&mut header).is_err() || &header[..3] != b"ID3" {
        return Id3Marks::default();
    }
    let size = u64::from(syncsafe(&header[6..10]));
    if size > MAX_ID3 {
        return Id3Marks::default();
    }
    let mut tag = header.to_vec();
    if file.take(size).read_to_end(&mut tag).is_err() {
        return Id3Marks::default();
    }
    from_id3v2(&tag)
}

// -- MP4 ----------------------------------------------------------------------

/// What the `moov` box's contents say. `sample` reads that many bytes of the
/// file at that offset, for a chapter track's samples.
pub fn from_moov(moov: &[u8], sample: &mut dyn FnMut(u64, usize) -> Option<Vec<u8>>) -> Mp4Marks {
    let mut marks = Mp4Marks::default();
    let udta = find(moov, b"udta");
    if let Some(ilst) = udta
        .and_then(|u| find(u, b"meta"))
        // `meta` is a full box: four bytes of version and flags come first.
        .and_then(|m| m.get(4..))
        .and_then(|m| find(m, b"ilst"))
    {
        marks.stik = ilst_number(ilst, b"stik").and_then(|n| u8::try_from(n).ok());
        marks.podcast = ilst_number(ilst, b"pcst").is_some_and(|n| n != 0);
    }
    let by_track = chapter_track(moov, sample);
    let by_chpl = udta.and_then(|u| find(u, b"chpl")).map(from_chpl).unwrap_or_default();
    // The track is what players follow when a file has both.
    marks.chapters = normalise(if by_track.is_empty() { by_chpl } else { by_track });
    marks
}

/// The number in iTunes' atom `name` of `ilst`: its `data` box holds a
/// version and flags word, a locale word, and then the value, one to eight
/// bytes big-endian.
fn ilst_number(ilst: &[u8], name: &[u8; 4]) -> Option<u64> {
    let atom = find(ilst, name)?;
    let data = find(atom, b"data")?.get(8..)?;
    if data.is_empty() || data.len() > 8 {
        return None;
    }
    Some(data.iter().fold(0u64, |n, b| (n << 8) | u64::from(*b)))
}

/// Nero's chapter list, in `udta`: a version, flags, (for version 1 a
/// reserved word,) a count byte, then for each a start in 100 ns units, a
/// title length byte and the title.
fn from_chpl(chpl: &[u8]) -> Vec<Chapter> {
    let version = chpl.first().copied().unwrap_or(0);
    let mut at = if version == 1 { 9 } else { 5 };
    let Some(count) = chpl.get(at - 1).copied() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for _ in 0..count {
        let Some(start) = be64(chpl, at) else { break };
        let Some(len) = chpl.get(at + 8).map(|n| usize::from(*n)) else { break };
        let Some(title) = chpl.get(at + 9..at + 9 + len) else { break };
        out.push(Chapter {
            start_ms: start / 10_000,
            title: clean(&String::from_utf8_lossy(title)),
        });
        at += 9 + len;
    }
    out
}

/// The chapters a text track holds, when a track names it with `tref/chap`.
fn chapter_track(
    moov: &[u8],
    sample: &mut dyn FnMut(u64, usize) -> Option<Vec<u8>>,
) -> Vec<Chapter> {
    let traks: Vec<&[u8]> = boxes(moov).filter(|(n, _)| n == b"trak").map(|(_, t)| t).collect();
    let named: Vec<u32> = traks
        .iter()
        .filter_map(|t| find(find(t, b"tref")?, b"chap"))
        .flat_map(|ids| ids.as_chunks::<4>().0.iter().map(|c| u32::from_be_bytes(*c)))
        .take(8)
        .collect();
    for id in named {
        let Some(trak) = traks.iter().find(|t| track_id(t) == Some(id)) else { continue };
        let found = text_track(trak, sample);
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

fn track_id(trak: &[u8]) -> Option<u32> {
    let tkhd = find(trak, b"tkhd")?;
    be32(tkhd, if *tkhd.first()? == 1 { 20 } else { 12 })
}

/// A text track's samples as chapters: each sample's start time from `stts`,
/// where it is in the file from `stsc`, `stco`/`co64` and `stsz`, and its
/// title -- a 16-bit length, then the text.
fn text_track(trak: &[u8], sample: &mut dyn FnMut(u64, usize) -> Option<Vec<u8>>) -> Vec<Chapter> {
    let Some(mdia) = find(trak, b"mdia") else { return Vec::new() };
    let Some(mdhd) = find(mdia, b"mdhd") else { return Vec::new() };
    let scale = be32(mdhd, if mdhd.first() == Some(&1) { 20 } else { 12 }).unwrap_or(0);
    if scale == 0 {
        return Vec::new();
    }
    let Some(stbl) = find(mdia, b"minf").and_then(|m| find(m, b"stbl")) else {
        return Vec::new();
    };
    let starts = sample_starts(find(stbl, b"stts"));
    let sizes = sample_sizes(find(stbl, b"stsz"));
    let places = sample_places(stbl, &sizes);
    let mut out = Vec::new();
    for (n, ((start, size), at)) in starts.iter().zip(&sizes).zip(&places).enumerate() {
        if n >= MAX_CHAPTERS {
            break;
        }
        let want = usize::try_from(*size).unwrap_or(usize::MAX).min(MAX_SAMPLE);
        let Some(bytes) = sample(*at, want) else { continue };
        let title = text_sample(&bytes);
        out.push(Chapter { start_ms: start.saturating_mul(1000) / u64::from(scale), title });
    }
    out
}

/// Each sample's start, in the track's own units, from `stts`'s runs.
fn sample_starts(stts: Option<&[u8]>) -> Vec<u64> {
    let Some(stts) = stts else { return Vec::new() };
    let entries = be32(stts, 4).unwrap_or(0) as usize;
    let (mut at, mut time) = (Vec::new(), 0u64);
    'runs: for i in 0..entries.min(MAX_CHAPTERS) {
        let (Some(count), Some(delta)) = (be32(stts, 8 + i * 8), be32(stts, 12 + i * 8)) else {
            break;
        };
        for _ in 0..count {
            if at.len() >= MAX_CHAPTERS {
                break 'runs;
            }
            at.push(time);
            time += u64::from(delta);
        }
    }
    at
}

/// Each sample's size from `stsz`: one size for all, or a table.
fn sample_sizes(stsz: Option<&[u8]>) -> Vec<u32> {
    let Some(stsz) = stsz else { return Vec::new() };
    let (fixed, count) = (be32(stsz, 4).unwrap_or(0), be32(stsz, 8).unwrap_or(0) as usize);
    let count = count.min(MAX_CHAPTERS);
    if fixed != 0 {
        return vec![fixed; count];
    }
    (0..count).map_while(|i| be32(stsz, 12 + i * 4)).collect()
}

/// Each sample's offset in the file: the chunk it is in (`stco` or `co64`),
/// by how many samples `stsc` puts in each chunk, and the sizes before it in
/// the chunk.
fn sample_places(stbl: &[u8], sizes: &[u32]) -> Vec<u64> {
    let chunks: Vec<u64> = if let Some(stco) = find(stbl, b"stco") {
        let n = (be32(stco, 4).unwrap_or(0) as usize).min(MAX_CHAPTERS);
        (0..n).map_while(|i| be32(stco, 8 + i * 4).map(u64::from)).collect()
    } else if let Some(co64) = find(stbl, b"co64") {
        let n = (be32(co64, 4).unwrap_or(0) as usize).min(MAX_CHAPTERS);
        (0..n).map_while(|i| be64(co64, 8 + i * 8)).collect()
    } else {
        return Vec::new();
    };
    // (first chunk, samples per chunk): chunks count from one.
    let runs: Vec<(usize, usize)> = find(stbl, b"stsc")
        .map(|stsc| {
            let n = (be32(stsc, 4).unwrap_or(0) as usize).min(MAX_CHAPTERS);
            (0..n)
                .map_while(|i| {
                    Some((be32(stsc, 8 + i * 12)? as usize, be32(stsc, 12 + i * 12)? as usize))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut out = Vec::new();
    let mut sample = 0usize;
    for (index, chunk) in chunks.iter().enumerate() {
        let per =
            runs.iter().rev().find(|(first, _)| *first <= index + 1).map_or(1, |(_, per)| *per);
        let mut at = *chunk;
        for _ in 0..per {
            let Some(size) = sizes.get(sample) else { return out };
            out.push(at);
            at = at.saturating_add(u64::from(*size));
            sample += 1;
        }
    }
    out
}

/// A QuickTime text sample: a 16-bit length and then that many bytes of
/// UTF-8, or UTF-16 with a byte order mark. Anything after (style records)
/// is passed over.
fn text_sample(bytes: &[u8]) -> String {
    let len = usize::from(be16(bytes, 0).unwrap_or(0));
    let text = bytes.get(2..2 + len.min(bytes.len().saturating_sub(2))).unwrap_or_default();
    clean(&match text {
        [0xFE, 0xFF, rest @ ..] => utf16(rest, true),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, false),
        _ => String::from_utf8_lossy(text).into_owned(),
    })
}

fn utf16(bytes: &[u8], big: bool) -> String {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| if big { u16::from_be_bytes(*c) } else { u16::from_le_bytes(*c) });
    char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect()
}

// -- ID3v2 --------------------------------------------------------------------

/// The chapters and podcast flag in a whole ID3v2 tag (its ten-byte header
/// first). Only versions 2.3 and 2.4 have `CHAP`; the 2.2 flag is `PCS`.
pub fn from_id3v2(tag: &[u8]) -> Id3Marks {
    let mut marks = Id3Marks::default();
    if tag.get(..3) != Some(b"ID3") {
        return marks;
    }
    let (major, flags) = (tag.get(3).copied().unwrap_or(0), tag.get(5).copied().unwrap_or(0));
    let Some(size) = tag.get(6..10).map(syncsafe) else { return marks };
    let Some(body) = tag.get(10..10usize.saturating_add(size as usize).min(tag.len())) else {
        return marks;
    };
    let body = if flags & 0x80 != 0 { deunsync(body) } else { body.to_vec() };
    // An extended header: 2.3 gives its size without its own four bytes,
    // 2.4 with them, as a syncsafe number.
    let mut at = 0;
    if flags & 0x40 != 0 && major >= 3 {
        let ext = body.get(..4).unwrap_or(&[0; 4]);
        at = match major {
            3 => 4 + u32::from_be_bytes([ext[0], ext[1], ext[2], ext[3]]) as usize,
            _ => syncsafe(ext) as usize,
        };
    }
    let rest = body.get(at..).unwrap_or_default();
    let mut chapters = Vec::new();
    for frame in id3_frames(rest, major) {
        match (major, frame.id.as_slice()) {
            (2, b"PCS") | (3.., b"PCST") => marks.podcast = true,
            (3.., b"CHAP") if chapters.len() < MAX_CHAPTERS => {
                if let Some(chapter) = chap_frame(&frame.data, major) {
                    chapters.push(chapter);
                }
            }
            _ => {}
        }
    }
    marks.chapters = normalise(chapters);
    marks
}

struct Frame {
    id: Vec<u8>,
    data: Vec<u8>,
}

/// The frames in `body`, up to where padding starts. A frame that is
/// compressed or encrypted, or larger than [`MAX_FRAME`], is passed over.
fn id3_frames(body: &[u8], major: u8) -> Vec<Frame> {
    let mut out = Vec::new();
    let mut at = 0usize;
    let head = if major == 2 { 6 } else { 10 };
    while out.len() < 8 * MAX_CHAPTERS {
        let Some(header) = body.get(at..at + head) else { break };
        if header[0] == 0 {
            break;
        }
        let id = header[..if major == 2 { 3 } else { 4 }].to_vec();
        let (size, flags) = match major {
            2 => (u32::from_be_bytes([0, header[3], header[4], header[5]]) as usize, 0u16),
            3 => (
                u32::from_be_bytes([header[4], header[5], header[6], header[7]]) as usize,
                u16::from_be_bytes([header[8], header[9]]),
            ),
            _ => (syncsafe(&header[4..8]) as usize, u16::from_be_bytes([header[8], header[9]])),
        };
        at += head;
        let Some(end) = at.checked_add(size).filter(|e| *e <= body.len()) else { break };
        let mut data = &body[at..end];
        at = end;
        if size > MAX_FRAME || !id.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
            continue;
        }
        let (mut compressed, mut unsync) = (false, false);
        if major == 3 {
            compressed = flags & 0x00C0 != 0; // compression, encryption
            if flags & 0x0020 != 0 {
                data = data.get(1..).unwrap_or_default(); // a group id byte
            }
        } else if major >= 4 {
            compressed = flags & 0x000C != 0; // compression, encryption
            unsync = flags & 0x0002 != 0;
            // The spec's order: the group id byte comes before the data length word.
            if flags & 0x0040 != 0 {
                data = data.get(1..).unwrap_or_default(); // a group id byte
            }
            if flags & 0x0001 != 0 {
                data = data.get(4..).unwrap_or_default(); // a data length word
            }
        }
        if compressed {
            continue;
        }
        let data = if unsync { deunsync(data) } else { data.to_vec() };
        out.push(Frame { id, data });
    }
    out
}

/// A `CHAP` frame: its element id, start and end in milliseconds, two byte
/// offsets, then frames of its own, of which the title is `TIT2`.
fn chap_frame(data: &[u8], major: u8) -> Option<Chapter> {
    let id_end = data.iter().position(|b| *b == 0)?;
    let rest = data.get(id_end + 1..)?;
    let start = be32(rest, 0)?;
    // Four 32-bit numbers: start, end, and two offsets.
    let subframes = rest.get(16..)?;
    let title = id3_frames(subframes, major)
        .into_iter()
        .find(|f| f.id == b"TIT2")
        .map(|f| id3_text(&f.data))
        .unwrap_or_default();
    Some(Chapter { start_ms: u64::from(start), title })
}

/// A text frame's text: an encoding byte, then the text in it.
fn id3_text(data: &[u8]) -> String {
    let Some((&encoding, text)) = data.split_first() else { return String::new() };
    let text = match encoding {
        1 => match text {
            [0xFE, 0xFF, rest @ ..] => utf16(rest, true),
            [0xFF, 0xFE, rest @ ..] => utf16(rest, false),
            _ => utf16(text, false),
        },
        2 => utf16(text, true),
        3 => String::from_utf8_lossy(text).into_owned(),
        // ISO 8859-1: every byte is the character with its number.
        _ => text.iter().map(|b| char::from(*b)).collect(),
    };
    clean(text.split('\0').next().unwrap_or_default())
}

/// A 28-bit number in four bytes of seven bits each.
fn syncsafe(bytes: &[u8]) -> u32 {
    bytes.iter().take(4).fold(0, |n, b| (n << 7) | u32::from(b & 0x7F))
}

/// Undo unsynchronisation: every `FF 00` was an `FF`.
fn deunsync(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        out.push(data[i]);
        i += if data[i] == 0xFF && data.get(i + 1) == Some(&0) { 2 } else { 1 };
    }
    out
}

// -- Vorbis comments ------------------------------------------------------------

/// Chapters from a Vorbis comment list (FLAC, Ogg Vorbis, Opus), where
/// `CHAPTER001=00:00:00.000` is a start and `CHAPTER001NAME=` its title.
pub fn from_vorbis<'a>(tags: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<Chapter> {
    let mut found: BTreeMap<u32, (Option<u64>, String)> = BTreeMap::new();
    for (key, value) in tags {
        let key = key.to_ascii_uppercase();
        let Some(rest) = key.strip_prefix("CHAPTER") else { continue };
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let (Ok(number), name) = (rest[..digits].parse::<u32>(), &rest[digits..]) else {
            continue;
        };
        if digits == 0 || found.len() >= MAX_CHAPTERS && !found.contains_key(&number) {
            continue;
        }
        let entry = found.entry(number).or_default();
        match name {
            "" => entry.0 = clock(value),
            "NAME" => entry.1 = clean(value),
            _ => {}
        }
    }
    normalise(
        found
            .into_values()
            .filter_map(|(start, title)| Some(Chapter { start_ms: start?, title }))
            .collect(),
    )
}

/// `HH:MM:SS` or `HH:MM:SS.mmm`, as milliseconds.
fn clock(text: &str) -> Option<u64> {
    let mut parts = text.trim().splitn(3, ':');
    let hours: u64 = parts.next()?.trim().parse().ok()?;
    let minutes: u64 = parts.next()?.trim().parse().ok()?;
    let seconds = parts.next()?.trim();
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    let whole: u64 = whole.parse().ok()?;
    let mut millis = 0u64;
    for (place, digit) in fraction.chars().take(3).enumerate() {
        millis += u64::from(digit.to_digit(10)?) * [100, 10, 1][place];
    }
    if minutes >= 60 || whole >= 61 {
        return None;
    }
    Some(((hours * 60 + minutes) * 60 + whole) * 1000 + millis)
}

// -- Shared ---------------------------------------------------------------------

/// A title made safe to show and to hand to a model: control characters out,
/// white space folded, cut to [`MAX_TITLE`] characters.
fn clean(title: &str) -> String {
    let folded: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    folded.chars().take(MAX_TITLE).collect()
}

/// Sorted by start, one to a moment (the first with a title wins), at most
/// [`MAX_CHAPTERS`], and a chapter with no title called by its number.
fn normalise(mut chapters: Vec<Chapter>) -> Vec<Chapter> {
    chapters.sort_by_key(|c| c.start_ms);
    let mut out: Vec<Chapter> = Vec::new();
    for chapter in chapters {
        match out.last_mut() {
            Some(last) if last.start_ms == chapter.start_ms => {
                if last.title.is_empty() {
                    last.title = chapter.title;
                }
            }
            _ => out.push(chapter),
        }
    }
    out.truncate(MAX_CHAPTERS);
    for (n, chapter) in out.iter_mut().enumerate() {
        if chapter.title.is_empty() {
            chapter.title = format!("Chapter {}", n + 1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    fn no_samples(_: u64, _: usize) -> Option<Vec<u8>> {
        None
    }

    fn chapter(start_ms: u64, title: &str) -> Chapter {
        Chapter { start_ms, title: title.into() }
    }

    #[test]
    fn nero_chapters_are_read_from_the_chpl_box() {
        let mut chpl = vec![1, 0, 0, 0, 0, 0, 0, 0, 2];
        for (start_ms, title) in [(0u64, "Opening"), (90_500, "Chapter two")] {
            chpl.extend_from_slice(&(start_ms * 10_000).to_be_bytes());
            chpl.push(title.len() as u8);
            chpl.extend_from_slice(title.as_bytes());
        }
        let moov = atom(b"udta", &atom(b"chpl", &chpl));
        let marks = from_moov(&moov, &mut no_samples);
        assert_eq!(marks.chapters, vec![chapter(0, "Opening"), chapter(90_500, "Chapter two")]);
    }

    #[test]
    fn a_chpl_that_lies_about_its_count_gives_what_is_there() {
        let mut chpl = vec![0, 0, 0, 0, 200];
        chpl.extend_from_slice(&5_000_000u64.to_be_bytes());
        chpl.push(3);
        chpl.extend_from_slice(b"One");
        let moov = atom(b"udta", &atom(b"chpl", &chpl));
        assert_eq!(from_moov(&moov, &mut no_samples).chapters, vec![chapter(500, "One")]);
    }

    /// An audio track that names a text track for its chapters, whose samples
    /// are two to a chunk and read through the closure from "the file".
    #[test]
    fn a_quicktime_chapter_track_is_followed_through_its_tables() {
        let u32s = |n: &[u32]| n.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
        let full = |entries: &[u32]| [vec![0u8; 4], u32s(entries)].concat();
        let audio = atom(
            b"trak",
            &[
                atom(b"tkhd", &[vec![0u8; 12], u32s(&[1])].concat()),
                atom(b"tref", &atom(b"chap", &u32s(&[2]))),
            ]
            .concat(),
        );
        let stbl = [
            // Three samples: 0 s, 30 s and 90 s, in a track counting in 1000 ths.
            atom(b"stts", &full(&[2, 2, 30_000, 1, 60_000])),
            atom(b"stsz", &full(&[0, 3, 7, 7, 9])),
            // Chunks of two samples, then of one.
            atom(b"stsc", &full(&[2, 1, 2, 1, 2, 1, 1])),
            atom(b"stco", &full(&[2, 100, 200])),
        ]
        .concat();
        let mdia = atom(
            b"mdia",
            &[
                atom(b"mdhd", &[vec![0u8; 12], u32s(&[1000, 0])].concat()),
                atom(b"minf", &atom(b"stbl", &stbl)),
            ]
            .concat(),
        );
        let text =
            atom(b"trak", &[atom(b"tkhd", &[vec![0u8; 12], u32s(&[2])].concat()), mdia].concat());
        let moov = [audio, text].concat();
        let file = |at: u64, len: usize| {
            let title = match at {
                100 => "Intro",
                107 => "Middle",
                200 => "End",
                _ => return None,
            };
            let mut sample = (title.len() as u16).to_be_bytes().to_vec();
            sample.extend_from_slice(title.as_bytes());
            sample.resize(len.max(sample.len()), 0);
            Some(sample)
        };
        let marks = from_moov(&moov, &mut { file });
        assert_eq!(
            marks.chapters,
            vec![chapter(0, "Intro"), chapter(30_000, "Middle"), chapter(60_000, "End")]
        );
    }

    #[test]
    fn itunes_kind_marks_are_read_from_ilst() {
        let data = |value: u8| atom(b"data", &[0, 0, 0, 21, 0, 0, 0, 0, value]);
        let ilst = atom(b"ilst", &[atom(b"stik", &data(21)), atom(b"pcst", &data(1))].concat());
        let meta = atom(b"meta", &[vec![0u8; 4], ilst].concat());
        let marks = from_moov(&atom(b"udta", &meta), &mut no_samples);
        assert_eq!(marks.stik, Some(21));
        assert!(marks.podcast);
        assert!(marks.chapters.is_empty());
        assert_eq!(from_moov(&[], &mut no_samples), Mp4Marks::default());
    }

    fn id3_frame(id: &[u8; 4], body: &[u8], v4: bool) -> Vec<u8> {
        let mut out = id.to_vec();
        if v4 {
            let n = body.len() as u32;
            out.extend_from_slice(&[
                (n >> 21) as u8 & 0x7F,
                (n >> 14) as u8 & 0x7F,
                (n >> 7) as u8 & 0x7F,
                n as u8 & 0x7F,
            ]);
        } else {
            out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        }
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(body);
        out
    }

    fn id3_tag(major: u8, frames: &[u8]) -> Vec<u8> {
        let n = frames.len() as u32;
        let mut out = vec![b'I', b'D', b'3', major, 0, 0];
        out.extend_from_slice(&[
            (n >> 21) as u8 & 0x7F,
            (n >> 14) as u8 & 0x7F,
            (n >> 7) as u8 & 0x7F,
            n as u8 & 0x7F,
        ]);
        out.extend_from_slice(frames);
        out
    }

    fn chap(id: &str, start: u32, title: &str, v4: bool) -> Vec<u8> {
        let mut body = id.as_bytes().to_vec();
        body.push(0);
        for n in [start, start + 1000, u32::MAX, u32::MAX] {
            body.extend_from_slice(&n.to_be_bytes());
        }
        let mut text = vec![3u8];
        text.extend_from_slice(title.as_bytes());
        body.extend_from_slice(&id3_frame(b"TIT2", &text, v4));
        id3_frame(b"CHAP", &body, v4)
    }

    #[test]
    fn id3_chap_frames_are_read_in_both_versions_with_their_titles() {
        for (major, v4) in [(3u8, false), (4u8, true)] {
            let frames = [
                id3_frame(b"PCST", &[0, 0, 0, 0], v4),
                chap("ch2", 61_000, "Two", v4),
                chap("ch1", 0, "One \u{0007}\n bell", v4),
            ]
            .concat();
            let marks = from_id3v2(&id3_tag(major, &frames));
            assert!(marks.podcast, "v2.{major}");
            assert_eq!(marks.chapters, vec![chapter(0, "One bell"), chapter(61_000, "Two")]);
        }
    }

    #[test]
    fn an_id3v24_frame_with_a_group_id_and_a_data_length_is_read_in_the_spec_order() {
        let plain = chap("ch1", 7_000, "Seven", true);
        // Rebuild the CHAP frame with the grouping and data-length flags set:
        // the group id byte comes first, then the four-byte data length.
        let body = &plain[10..];
        let mut extra = vec![9u8, 0, 0, 0, body.len() as u8];
        extra.extend_from_slice(body);
        let n = extra.len() as u32;
        let mut frame = b"CHAP".to_vec();
        frame.extend_from_slice(&[
            (n >> 21) as u8 & 0x7F,
            (n >> 14) as u8 & 0x7F,
            (n >> 7) as u8 & 0x7F,
            n as u8 & 0x7F,
        ]);
        frame.extend_from_slice(&[0, 0x41]);
        frame.extend_from_slice(&extra);
        let marks = from_id3v2(&id3_tag(4, &frame));
        assert_eq!(marks.chapters, vec![chapter(7_000, "Seven")]);
    }

    #[test]
    fn an_id3_tag_that_is_cut_short_or_not_one_gives_nothing() {
        let mut tag = id3_tag(4, &chap("a", 0, "A", true));
        tag.truncate(tag.len() - 5);
        assert!(from_id3v2(&tag).chapters.is_empty());
        assert_eq!(from_id3v2(b"RIFF....WAVE"), Id3Marks::default());
        assert_eq!(from_id3v2(&[]), Id3Marks::default());
    }

    #[test]
    fn vorbis_chapters_pair_each_start_with_its_name_and_ignore_the_rest() {
        let tags = [
            ("CHAPTER002", "01:02:03.5"),
            ("CHAPTER002NAME", "Later"),
            ("chapter001", "00:00:00.000"),
            ("TITLE", "A book"),
            ("CHAPTER003", "not a time"),
            ("CHAPTERXNAME", "stray"),
        ];
        assert_eq!(from_vorbis(tags), vec![chapter(0, "Chapter 1"), chapter(3_723_500, "Later")]);
        assert!(from_vorbis([("ARTIST", "Nobody")]).is_empty());
    }

    #[test]
    fn chapters_are_sorted_and_one_to_a_moment() {
        let out = normalise(vec![chapter(5, ""), chapter(1, "A"), chapter(5, "B")]);
        assert_eq!(out, vec![chapter(1, "A"), chapter(5, "B")]);
        let many = (0..5_000).map(|n| chapter(n, "x")).collect();
        assert_eq!(normalise(many).len(), MAX_CHAPTERS);
    }
}
