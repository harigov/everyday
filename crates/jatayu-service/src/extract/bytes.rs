//! Bytes in no catalog -- a mail attachment -- read as a catalogued file of
//! the same name and type would be. See [`super::text_of_bytes`].
//!
//! The kind of thing it is comes from what its first bytes say when they say
//! something different from its name: an attachment called `notes.txt` that
//! is a JPEG is a picture, and is looked at as one, not read as text. The
//! name and the declared type are the sender's, and only a hint.

use std::sync::Arc;

use jatayu_core::Vault;
use jatayu_core::documents::{DocFormat, DocText};
use jatayu_core::error::{Error, Result as CoreResult};

use super::queue::{self, Priority, Subject};
use super::{Bytes, Spend, hash_bytes, is_final_for};
use crate::documents::cache::DocCache;
use crate::documents::parse;
use crate::service::Service;

/// How much of the start is looked at to tell what the bytes are.
const SNIFF_BYTES: usize = 512;

/// See [`super::text_of_bytes`].
pub fn text_of_bytes(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    bytes: Bytes<'_>,
    spend: Spend,
) -> CoreResult<Arc<DocText>> {
    // The sender's name is theirs to write, and these sentences reach a model
    // outside `untrusted_text`: never in them.
    let name = "The attachment";
    let Some(format) = format_of(&bytes) else {
        return Err(Error::Invalid(format!(
            "{name} is not something that can be read here: documents, recordings, films and \
             pictures are"
        )));
    };
    let state = svc.documents().map_err(|e| Error::Invalid(e.to_string()))?;
    let hash = hash_bytes(bytes.bytes);

    if !format.is_media() {
        let key = state.cache().name(&DocCache::identity_of_hash(&hash));
        if let Some(text) = state.cache().get(&key) {
            return Ok(Arc::new(text));
        }
        if bytes.bytes.len() as u64 > parse::MAX_DOCUMENT_BYTES {
            return Err(Error::Invalid(format!(
                "{name} is {} MB, which is more than the {} MB a document is read up to",
                bytes.bytes.len() / (1024 * 1024),
                parse::MAX_DOCUMENT_BYTES / (1024 * 1024)
            )));
        }
        let text = parse::parse(format, bytes.bytes)
            .map_err(|e| Error::Invalid(format!("{name} could not be read: {e}")))?;
        if let Err(e) = state.cache().put(&key, &text) {
            tracing::warn!(error = %e, "extract: could not keep a parsed attachment");
        }
        return Ok(Arc::new(text));
    }

    let done = if format.reading() == jatayu_core::documents::Reading::Look {
        "looked at"
    } else {
        "listened to"
    };
    let kept = state.kept();
    let settings = vault.files_settings().unwrap_or_default();
    let read = |wait_over: bool| -> Option<CoreResult<Arc<DocText>>> {
        if let Some(text) = kept.get(&hash)
            && (is_final_for(&text, &settings) || wait_over || spend == Spend::No)
        {
            return Some(Ok(Arc::new(text)));
        }
        kept.failure(&hash).map(|why| Err(Error::Invalid(why)))
    };
    if let Some(answer) = read(false) {
        return answer;
    }
    let Spend::Wait(within) = spend else {
        return Err(Error::Invalid(format!("{name} has not been {done} yet")));
    };

    // Nothing here will read it: say so now, not after the wait.
    if !queue::can_run(vault) {
        return Err(Error::Invalid(super::no_worker("the attachment")));
    }

    // Written once, to a copy of its own the queue removes when it is done
    // with it; the bytes in memory are not held for the length of a
    // transcription.
    // The copy is named for what the bytes are: a decoder is told of the
    // format by its extension, and the sender's may say something else.
    let scratch_name =
        if DocFormat::of_name(bytes.name) == Some(format) { bytes.name } else { "attachment" };
    let path = queue::write_scratch(vault, scratch_name, bytes.bytes)
        .map_err(|e| Error::Invalid(e.message))?;
    queue::ask(
        svc,
        Subject::Bytes { hash: hash.clone(), name: bytes.name.to_string(), format, path },
        Priority::Asked,
    );
    super::wait(svc, &hash, within);
    if let Some(answer) = read(true) {
        return answer;
    }
    if let Some(why) = queue::blocked_reason(svc, &hash) {
        return Err(Error::Invalid(format!("{name} cannot be {done} just now: {why}")));
    }
    if let Some(why) = queue::failed_reason(svc, &hash) {
        return Err(Error::Invalid(why));
    }
    Err(Error::Invalid(match queue::progress_of_hash(svc, &hash) {
        Some((done_ms, total_ms)) if total_ms > 0 => format!(
            "{name} is still being {done}: {} of {} minutes done. Ask again in a few minutes.",
            done_ms / 60_000,
            total_ms.div_ceil(60_000)
        ),
        _ => format!("{name} is still being {done}. Ask again in a few minutes."),
    }))
}

/// What the bytes are: what their first bytes say when that is a different
/// kind of thing from what the name says, else what the name (or the
/// declared type) says.
fn format_of(bytes: &Bytes<'_>) -> Option<DocFormat> {
    let named = DocFormat::of_name(bytes.name).or_else(|| DocFormat::of_mime(bytes.mime));
    let head = &bytes.bytes[..bytes.bytes.len().min(SNIFF_BYTES)];
    let sniffed = crate::files::meta::sniff(head).and_then(DocFormat::of_mime);
    match (named, sniffed) {
        (Some(named), Some(sniffed)) if named.reading() != sniffed.reading() => Some(sniffed),
        (Some(named), _) => Some(named),
        (None, sniffed) => sniffed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(name: &str, mime: &str, bytes: &[u8]) -> Option<DocFormat> {
        format_of(&Bytes { name, mime, bytes })
    }

    #[test]
    fn the_name_decides_unless_the_bytes_are_another_kind_of_thing() {
        assert_eq!(of("budget.csv", "", b"a,b\n1,2"), Some(DocFormat::Csv));
        assert_eq!(of("scan.pdf", "application/pdf", b"%PDF-1.7"), Some(DocFormat::Pdf));
        assert_eq!(of("noname", "audio/mpeg", b"ID3"), Some(DocFormat::Audio));
        // A "text file" that is a JPEG is looked at, not read as text.
        assert_eq!(of("notes.txt", "text/plain", b"\xFF\xD8\xFF\xE0jfif"), Some(DocFormat::Image));
        assert_eq!(of("archive.zip", "application/zip", b"PK\x03\x04"), None);
    }
}
