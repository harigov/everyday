//! Reading a document, in the parse worker.
//!
//! The same readers the crate always had ([`crate::documents::parse`]); what
//! is new is where they run. The bytes arrive as the request's payload and
//! the parsed document leaves as JSON in the reply's payload, so nothing of
//! the vault is here and nothing the file does to the readers -- an
//! allocation they cannot satisfy under the worker's memory limit, a loop
//! that does not end, a stack that overflows -- can reach the process that
//! holds the key. What the worker cannot survive it dies of, and the server
//! says which file it was.

use super::dispatch::{Answer, err, ok};
use crate::documents::parse;
use crate::error::codes;
use crate::infer::wire::{MAX_FRAME, Req};

/// The most the worker will hand back: what fits in a frame, with the
/// header's room taken off. A document whose text is more than that is not
/// one the reader could show anyway.
const MAX_ANSWER: usize = MAX_FRAME - 64 * 1024;

const TOO_MUCH_TEXT: &str = "This document has more text in it than can be read.";

pub(super) fn handle(req: Req, payload: &[u8]) -> Answer {
    match req {
        Req::Parse { format } => {
            let limit = parse::MAX_DOCUMENT_BYTES;
            match parse::parse_within(format, payload, limit) {
                // A reader's own answer to a file it cannot read is words for
                // the person, and not a failure of the worker.
                Err(e) => err(codes::INVALID, e.0),
                Ok(doc) => match serde_json::to_vec(&doc) {
                    Ok(json) if json.len() <= MAX_ANSWER => Ok((serde_json::json!({}), json)),
                    Ok(_) => err(codes::INVALID, TOO_MUCH_TEXT),
                    Err(_) => err(codes::INVALID, "This document could not be read."),
                },
            }
        }
        Req::ParseResource { format, path } => {
            match parse::read_resource_here(format, payload, &path) {
                Some(file) => {
                    Ok((serde_json::json!({ "found": true, "mime": file.mime }), file.bytes))
                }
                None => ok(serde_json::json!({ "found": false })),
            }
        }
        _ => err(codes::INVALID, "that is not a request for the parse worker"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::documents::{DocFormat, DocText};

    #[test]
    fn markdown_comes_back_as_the_document_the_reader_made() {
        let md = b"# Title\n\nSome words.\n";
        let (header, payload) = handle(Req::Parse { format: DocFormat::Markdown }, md).unwrap();
        assert_eq!(header, serde_json::json!({}));
        let doc: DocText = serde_json::from_slice(&payload).unwrap();
        assert_eq!(doc, parse::parse_within(DocFormat::Markdown, md, 1 << 20).unwrap());
        assert!(!doc.blocks.is_empty());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_words_not_a_failure() {
        let refused = handle(Req::Parse { format: DocFormat::Pdf }, b"not a pdf").unwrap_err();
        assert_eq!(refused.code, codes::INVALID);
        assert!(!refused.message.is_empty());
    }

    #[test]
    fn a_resource_that_is_not_there_is_not_found() {
        let (header, payload) =
            handle(Req::ParseResource { format: DocFormat::Text, path: "a.png".into() }, b"hello")
                .unwrap();
        assert_eq!(header["found"], false);
        assert!(payload.is_empty());
    }

    #[test]
    fn nothing_else_is_answered() {
        assert_eq!(handle(Req::KitVad, &[]).unwrap_err().code, codes::INVALID);
    }
}
