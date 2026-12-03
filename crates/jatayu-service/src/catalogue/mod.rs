//! Putting files on the Library's shelves: a book found in the folder on
//! Books, a PDF with a DOI on Articles, an audiobook on Audiobooks, a film on
//! Movies, a show's episodes under the show on TV Shows, a podcast's episode
//! on Podcasts and an album's tracks under the album on Music.
//!
//! The rules -- which shelf, which work, when two files are one work -- are
//! the core's ([`jatayu_core::library::catalogue`]). Here is what needs the
//! vault and the file:
//!
//! - [`look`]: read what a file says about itself -- a document's metadata
//!   and first pages, a recording's or a film's tags and cover -- into what
//!   the rules go by.
//! - [`file`]: find or make the item, keep its files in order, store its
//!   cover and mark the file as looked at. One [`Catalogue`] per pass keeps
//!   the shelves it has read, so a folder of albums is not a scan of the
//!   library a track.
//! - [`task`]: the background pass over what is new in the folder, which
//!   adds what it finds on its own while
//!   [`FilesSettings::catalogue_files`](jatayu_core::files::FilesSettings::catalogue_files)
//!   is on.
//!
//! Every door that puts a file on a shelf comes through [`file`]: the pass,
//! "Add to library" (`create_item_from_file`) and the assistant's
//! `shelve_file` (through [`jatayu_core::documents::Documents::shelve`]).

pub mod file;
pub mod look;
pub mod task;

pub use file::{Catalogue, How, Mark, Plan, Settled, check_shelvable, shelve_now};
pub use look::{Cover, LookFor, Looked, look};
