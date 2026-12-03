//! The library domain: things you are interested in, and what you did with
//! them.
//!
//! One of the vault's optional domains. It holds a reading list, a watch
//! list, a shelf of games, the restaurants worth going back to and the
//! recipes worth cooking again — the *metadata* about them, never the things
//! themselves. Nothing here stores a book; it stores that you want to read
//! one, that you started it in March, and what you thought when you finished.
//!
//! A recipe is the one thing on these shelves whose metadata *is* most of
//! the thing — nobody keeps a recipe for its cover — so its ingredients and
//! its method are fields like a book's ISBN, written one entry per line (see
//! [`FieldType::List`]). The same goes for the cocktail on the Drinks shelf
//! beside the whisky you are working through.
//!
//! ```text
//!   Kind ────── Item ────── LogEntry
//!  (Books)     (Dune)      started 3 Mar, finished 2 Apr, ★★★★½
//! ```
//!
//! # Three decisions worth knowing about
//!
//! **A kind is data, not a variant.** [`Kind`] is a record in the vault with
//! a name, an icon, a set of extra [`fields`](FieldDef) and the verbs it
//! prefers ("reading" rather than "in progress"). The application seeds
//! twelve of them — see [`default_kinds`] — and the person using it can edit those
//! or add "Board games", "Wines", "Podcasts I owe someone an opinion on"
//! without a release. A closed Rust enum would have made every new category
//! a schema migration, and there is no end to the list of things a person
//! can be interested in.
//!
//! Contrast [`ItemStatus`], which *is* a closed set, for the same reason
//! [`TaskStatus`](crate::task::TaskStatus) is: "how long do things sit on my
//! wishlist" is a question worth being able to ask across every kind at
//! once, and per-kind statuses would make it unanswerable. What varies per
//! kind is the *label* on a status, not the status.
//!
//! **What happened is a record, not a field.** An [`Item`] does not have a
//! "date watched". It has any number of [`LogEntry`] rows pointing at it,
//! each dated. That is what makes "what did I read last year", "how many
//! times have I been back to that restaurant" and "I re-watched it and liked
//! it less this time" expressible at all — one field would overwrite the
//! previous answer every time. It is the same shape, and the same argument,
//! as [`TimeBlock`](crate::task::TimeBlock) in the task domain.
//!
//! **Ratings are stored out of 100 and shown out of five.** A `u8` in
//! `0..=100` holds every scale anyone might want to import — five stars, ten
//! points, a percentage from a review site — without the app having to pick
//! one and lose precision on the others. [`stars`] and [`from_stars`] are the
//! conversion the interface uses; see them for why halves survive the round
//! trip and thirds do not.
//!
//! # Where the pictures come from
//!
//! A cover is a [`BlobId`](crate::BlobId): the same content-addressed,
//! chunk-encrypted store that holds photographs in a journal entry. It is
//! *downloaded once and kept*, never hot-linked, which is not a caching
//! decision but a privacy one — a `<img src="https://covers…">` in the
//! webview would tell a stranger's server which books are on your shelf
//! every time you opened the app. See [`crate::websearch`] for the fetch,
//! and note that the webview's content security policy does not permit the
//! alternative even if this changed its mind.
//!
//! # When there is a file
//!
//! "Nothing here stores a book" has one exception, and it is a reference: an
//! item can name the files that *are* the thing -- a book's EPUB, an article's
//! PDF -- in [`Item::files`], and the files app keeps them. The first is the
//! one the reader opens and the assistant reads. [`catalogue`] says what a
//! file is -- a book, an article, an audiobook, a film, a show's episode, an
//! album's track -- and makes or finds the item for it, for every door that
//! puts files on shelves: the pass over new files, "Add to library" and the
//! assistant. [`item_from_document`] and [`shelf_for_document`] are what "Add
//! to library" falls back on for a file the catalogue has no shelf for.

pub mod catalogue;

use crate::documents::{ContentKind, DocFormat, DocMeta, MediaFacts};
use crate::id::{BlobId, EntryId, EventId, FileId, ItemId, KindId, LogId, TaskId, ThreadId};
use crate::purpose::Purpose;
use crate::timestamped::Timestamped;
use crate::websearch::{doi_of, join_authors, plain_text, trim_summary, year_from_text};
use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ── Kinds ────────────────────────────────────────────────────────────────

/// What a kind calls the three states an item can be in.
///
/// "In progress" is what a database would say. A person says they are
/// *reading* a book, *watching* a series and *playing* a game, and an
/// application that insists on one word for all three reads like a form.
/// Four strings is a cheap price for the interface never having to be
/// generic about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Verbs {
    /// The wishlist, in this kind's language: "To read", "To watch".
    pub wishlist: String,
    /// Underway: "Reading", "Watching", "Playing".
    pub active: String,
    /// Finished: "Read", "Watched", "Played".
    pub done: String,
    /// The past participle used in a sentence — "Read on 4 March". Lower
    /// case, because it lands mid-line.
    pub log: String,
}

impl Verbs {
    pub fn new(wishlist: &str, active: &str, done: &str, log: &str) -> Self {
        Self {
            wishlist: wishlist.into(),
            active: active.into(),
            done: done.into(),
            log: log.into(),
        }
    }

    /// The generic set, for a kind somebody added themselves and did not
    /// bother to give words to.
    pub fn generic() -> Self {
        Self::new("To try", "Underway", "Done", "finished")
    }

    pub fn for_status(&self, status: ItemStatus) -> &str {
        match status {
            ItemStatus::Wishlist => &self.wishlist,
            ItemStatus::Active => &self.active,
            ItemStatus::Paused => "Paused",
            ItemStatus::Done => &self.done,
            ItemStatus::Abandoned => "Given up",
        }
    }
}

/// How one of a kind's extra fields is written.
///
/// Presentation, not validation: everything is stored as a string in
/// [`Item::facts`] whatever this says. It decides which control the detail
/// panel draws and how the value is aligned, and nothing else — a `Number`
/// field holding "circa 1890" is a slightly untidy record, not a broken one,
/// and refusing it would be the interface arguing with somebody about their
/// own shelf.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum FieldType {
    /// A paragraph rather than a line: an address, a note on the wine.
    Multiline,
    Number,
    /// `YYYY-MM-DD`.
    Date,
    /// Rendered as a link, opened in the system browser.
    Url,
    /// One entry per line, and long enough to want the panel's full width: a
    /// recipe's ingredients, its method.
    ///
    /// Still one string in [`Item::facts`], split on newlines by whoever
    /// reads it. A list that is a string survives every importer and every
    /// spreadsheet untouched; one that was a JSON array would be the only
    /// fact that is not.
    List,
    /// A line. Also what a type this build has never heard of reads as, so a
    /// shelf written by a newer build is a shelf with a plain field on it
    /// rather than a shelf that will not open -- and last for that reason
    /// alone, because serde's catch-all has to be.
    ///
    /// It is a lossy reading, not a round trip. Saving that shelf from this
    /// build -- a rename, a new colour -- writes `text` back, and the newer
    /// build then draws the field as a plain line for good. What is lost is
    /// only how the field is drawn: every value on every item is a string
    /// in [`Item::facts`] and survives untouched. The alternative, a shelf
    /// that fails to load in an older build, loses the whole shelf from
    /// view, which is the worse of the two.
    #[default]
    #[serde(other)]
    Text,
}

impl FieldType {
    pub const ALL: [FieldType; 6] = [
        FieldType::Text,
        FieldType::Multiline,
        FieldType::Number,
        FieldType::Date,
        FieldType::Url,
        FieldType::List,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            FieldType::Text => "text",
            FieldType::Multiline => "multiline",
            FieldType::Number => "number",
            FieldType::Date => "date",
            FieldType::Url => "url",
            FieldType::List => "list",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.as_str() == s)
    }
}

/// One extra field a kind adds to its items.
///
/// `key` is what indexes [`Item::facts`] and is stable; `label` is what the
/// interface prints and can be changed freely. Keeping them apart is what
/// lets somebody rename "Author" to "Written by" without every book losing
/// its author.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FieldDef {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub field_type: FieldType,
    /// Greyed-out example text. Worth more than a tooltip on a field like
    /// "ISBN" that people fill in once a year.
    #[serde(default)]
    pub placeholder: String,
    /// Values the field offers as you type: "Hike", "Museum", "Play area"
    /// for the type of a place.
    ///
    /// Offered, not enforced, for the reason the whole type is presentation:
    /// the one place nobody thought of is the one somebody wants to record,
    /// and a closed list would make them file it under "Other". Always
    /// written, even when empty, because the interface reads it as a list.
    #[serde(default)]
    pub suggestions: Vec<String>,
}

impl FieldDef {
    pub fn new(key: &str, label: &str, field_type: FieldType) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            field_type,
            placeholder: String::new(),
            suggestions: Vec::new(),
        }
    }

    pub fn with_placeholder(mut self, placeholder: &str) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn with_suggestions(mut self, suggestions: &[&str]) -> Self {
        self.suggestions = suggestions.iter().map(|s| s.to_string()).collect();
        self
    }
}

/// A category of thing you keep track of.
///
/// See the module docs for why this is a record rather than an enum. The
/// interface lists these down the sidebar the way it lists journals and
/// projects, and every [`Item`] belongs to exactly one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Kind {
    pub id: KindId,
    /// Stable machine name — `book`, `film`, `restaurant`. What the metadata
    /// lookups key on, and what quick capture matches when you type
    /// `Dune #book`. Distinct from `name`, which is free to be renamed —
    /// which is why the Movies shelf is still `film` underneath.
    pub slug: String,
    /// Plural, because it names a shelf: "Books", "Movies".
    pub name: String,
    /// Singular, because it names one thing and the buttons say "Add a
    /// book". Deriving this by chopping an "s" works for books and not for
    /// anything else.
    pub singular: String,
    /// A short emoji or glyph, as a journal and a project both carry.
    pub icon: String,
    /// `#rrggbb`. Tints the shelf and every card on it.
    pub color: String,
    pub verbs: Verbs,
    /// Extra fields, in the order the detail panel draws them.
    #[serde(default)]
    pub fields: Vec<FieldDef>,
    /// Which metadata source enriches this kind, by
    /// [`Source`](crate::websearch::Source) slug.
    ///
    /// A string rather than the enum, deliberately. This record is written
    /// into the vault; an older build reading a kind whose source it has
    /// never heard of should fall back to a plain web search, not fail to
    /// deserialize the whole shelf. See
    /// [`Source::from_slug`](crate::websearch::Source::from_slug), which
    /// treats anything unknown as the general case.
    ///
    /// The one exception is [`NO_SOURCE`], which means "never look these
    /// up" — see [`Kind::looks_things_up`].
    #[serde(default)]
    pub source: String,
    /// What progress through one of these is counted in: "page", "episode",
    /// "minute". Empty means this kind has no notion of being part-way
    /// through, which is the right answer for a restaurant.
    #[serde(default)]
    pub progress_unit: String,
    /// Manual ordering in the sidebar; ties broken by `name`.
    #[serde(default)]
    pub sort_order: i32,
    /// Seeded by the application rather than added by hand. Only affects
    /// what the interface offers to do about it — a built-in kind can be
    /// hidden but warns before it is deleted, because deleting it takes
    /// everything on the shelf.
    #[serde(default)]
    pub builtin: bool,
    /// Unticking hides the shelf without deleting it, exactly as unticking a
    /// calendar hides it without unsubscribing.
    #[serde(default = "yes")]
    pub visible: bool,
    /// The [`LIBRARY_REVISION`] the library had been brought up to when the
    /// application seeded or upgraded this shelf. Zero on a shelf made by
    /// hand, and on one written before there was such a thing.
    ///
    /// Kept on the shelves rather than in a settings row so that it travels
    /// with them and needs no new table. The library's revision is the
    /// *highest* of these, and only seeding and [`upgrade_kinds`] ever set
    /// one. So one shelf losing its stamp cannot make the library look old
    /// again. That happens when an older build or a client saves a shelf
    /// without the field, and it would otherwise bring back a Contacts shelf
    /// somebody deleted.
    #[serde(default)]
    pub revision: u32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

fn yes() -> bool {
    true
}

/// The [`Kind::source`] that means "never look these up".
///
/// A shelf of people is the case it exists for: typing a friend's name into
/// the add box must not send it to a search engine, and nothing a search
/// engine said about a stranger of the same name belongs on their card.
pub const NO_SOURCE: &str = "none";

impl Kind {
    pub fn new(slug: &str, name: &str, singular: &str) -> Self {
        let now = Timestamp::now();
        Self {
            id: KindId::new(),
            slug: slug.into(),
            name: name.into(),
            singular: singular.into(),
            icon: "\u{1f516}".into(), // bookmark
            color: DEFAULT_KIND_COLORS[0].to_string(),
            verbs: Verbs::generic(),
            fields: Vec::new(),
            source: String::new(),
            progress_unit: String::new(),
            sort_order: 0,
            builtin: false,
            visible: true,
            revision: 0,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn with_icon(mut self, icon: &str) -> Self {
        self.icon = icon.into();
        self
    }

    pub fn with_color(mut self, color: &str) -> Self {
        self.color = color.into();
        self
    }

    pub fn with_verbs(mut self, verbs: Verbs) -> Self {
        self.verbs = verbs;
        self
    }

    pub fn with_fields(mut self, fields: Vec<FieldDef>) -> Self {
        self.fields = fields;
        self
    }

    pub fn with_source(mut self, source: &str) -> Self {
        self.source = source.into();
        self
    }

    pub fn with_progress(mut self, unit: &str) -> Self {
        self.progress_unit = unit.into();
        self
    }

    /// May a title typed onto this shelf be sent to a metadata source?
    pub fn looks_things_up(&self) -> bool {
        self.source.trim() != NO_SOURCE
    }

    /// Can you be part-way through one of these?
    pub fn tracks_progress(&self) -> bool {
        !self.progress_unit.trim().is_empty()
    }

    /// The label for one of this kind's extra fields, or the key itself if
    /// the field has since been removed from the kind.
    ///
    /// Facts outlive field definitions on purpose: deleting "ISBN" from the
    /// Books kind must not silently delete the ISBN off four hundred books,
    /// because putting the field back has to bring them with it.
    pub fn field_label<'a>(&'a self, key: &'a str) -> &'a str {
        self.fields.iter().find(|f| f.key == key).map_or(key, |f| f.label.as_str())
    }
}

/// Shelf accents. The journal palette, so one vault has one set of colours.
pub const DEFAULT_KIND_COLORS: &[&str] = crate::model::DEFAULT_JOURNAL_COLORS;

/// The kinds a new vault starts with.
///
/// Twelve, covering what the brief asked for, and every one of them editable
/// and deletable afterwards. They are seeded rather than hard-coded so that
/// the first run is useful and the second run is yours: the application has
/// an opinion about where to start and none at all about where you end up.
///
/// `sort_order` is assigned by position here, so the sidebar's initial order
/// is the order of this list.
pub fn default_kinds() -> Vec<Kind> {
    let mut kinds = vec![
        Kind::new("book", "Books", "Book")
            .with_icon("\u{1f4d9}")
            .with_verbs(Verbs::new("To read", "Reading", "Read", "read"))
            .with_source("openLibrary")
            .with_progress("page")
            .with_fields(vec![
                FieldDef::new("author", "Author", FieldType::Text),
                FieldDef::new("pages", "Pages", FieldType::Number),
                FieldDef::new("publisher", "Publisher", FieldType::Text),
                FieldDef::new("isbn", "ISBN", FieldType::Text).with_placeholder("9780441013593"),
            ]),
        Kind::new("film", "Movies", "Movie")
            .with_icon("\u{1f3ac}")
            .with_verbs(Verbs::new("To watch", "Watching", "Watched", "watched"))
            .with_source("itunes")
            .with_progress("minute")
            .with_fields(vec![
                FieldDef::new("director", "Director", FieldType::Text),
                FieldDef::new("runtime", "Runtime (min)", FieldType::Number),
                FieldDef::new("genre", "Genre", FieldType::Text),
            ]),
        Kind::new("series", "TV Shows", "TV show")
            .with_icon("\u{1f4fa}")
            .with_verbs(Verbs::new("To watch", "Watching", "Watched", "watched"))
            .with_source("tvmaze")
            .with_progress("episode")
            .with_fields(vec![
                FieldDef::new("creator", "Created by", FieldType::Text),
                FieldDef::new("seasons", "Seasons", FieldType::Number),
                FieldDef::new("network", "Network", FieldType::Text),
            ]),
        Kind::new("music", "Music", "Album")
            .with_icon("\u{1f3b5}")
            .with_verbs(Verbs::new("To hear", "Listening", "Heard", "listened to"))
            .with_source("musicBrainz")
            .with_fields(vec![
                FieldDef::new("artist", "Artist", FieldType::Text),
                FieldDef::new("label", "Label", FieldType::Text),
                FieldDef::new("tracks", "Tracks", FieldType::Number),
            ]),
        Kind::new("game", "Games", "Game")
            .with_icon("\u{1f3ae}")
            .with_verbs(Verbs::new("To play", "Playing", "Played", "played"))
            .with_source("steam")
            .with_progress("hour")
            .with_fields(vec![
                FieldDef::new("developer", "Developer", FieldType::Text),
                FieldDef::new("platform", "Platform", FieldType::Text),
            ]),
        articles_kind(),
        Kind::new("podcast", "Podcasts", "Episode")
            .with_icon("\u{1f3a7}")
            .with_verbs(Verbs::new("To hear", "Listening", "Heard", "listened to"))
            .with_source("itunes")
            .with_progress("minute")
            .with_fields(vec![
                FieldDef::new("show", "Show", FieldType::Text),
                FieldDef::new("url", "Address", FieldType::Url),
            ]),
        audiobooks_kind(),
        Kind::new("restaurant", "Restaurants", "Restaurant")
            .with_icon("\u{1f37d}\u{fe0f}")
            .with_verbs(Verbs::new("To try", "Booked", "Been", "ate at"))
            .with_source("nominatim")
            .with_fields(vec![
                FieldDef::new("cuisine", "Cuisine", FieldType::Text),
                FieldDef::new("address", "Address", FieldType::Multiline),
                FieldDef::new("phone", "Telephone", FieldType::Text),
                FieldDef::new("url", "Website", FieldType::Url),
            ]),
        recipes_kind(),
        drinks_kind(),
        Kind::new("place", "Places", "Place")
            .with_icon("\u{1f5fa}\u{fe0f}")
            .with_verbs(Verbs::new("To visit", "Planning", "Visited", "visited"))
            .with_source("nominatim")
            .with_fields(vec![
                place_type_field(),
                FieldDef::new("country", "Country", FieldType::Text),
                FieldDef::new("address", "Address", FieldType::Multiline),
            ]),
        contacts_kind(),
    ];
    for (i, kind) in kinds.iter_mut().enumerate() {
        kind.builtin = true;
        kind.revision = LIBRARY_REVISION;
        kind.sort_order = i as i32;
        kind.color = DEFAULT_KIND_COLORS[i % DEFAULT_KIND_COLORS.len()].to_string();
    }
    kinds
}

/// Books to hear. A file of a recording put on a shelf by hand or by the
/// assistant lands here when its tags or its folder say it is a book read
/// aloud; its words are its transcript, read like a book's (see
/// [`shelf_for_media`]). Progress is in minutes, which is what a player
/// reports.
fn audiobooks_kind() -> Kind {
    Kind::new(AUDIOBOOK_SLUG, "Audiobooks", "Audiobook")
        .with_icon("\u{1f3a7}")
        .with_verbs(Verbs::new("To hear", "Listening", "Heard", "listened to"))
        .with_source("openLibrary")
        .with_progress("minute")
        .with_fields(vec![
            FieldDef::new("author", "Author", FieldType::Text),
            FieldDef::new("narrator", "Narrator", FieldType::Text),
        ])
}

/// What sort of place it is. First on the Places shelf, because it is the
/// question a shelf holding a hike and a museum is filtered by.
fn place_type_field() -> FieldDef {
    FieldDef::new("type", "Type", FieldType::Text)
        .with_placeholder("Hike, museum, play area…")
        .with_suggestions(&[
            "Beach",
            "Campsite",
            "Castle",
            "City",
            "Gallery",
            "Garden",
            "Hike",
            "Landmark",
            "Museum",
            "Park",
            "Play area",
            "Theme park",
            "Viewpoint",
            "Zoo",
        ])
}

/// Articles: a story somebody sent you, a post worth keeping, a paper.
///
/// Looked up on the plain web, which is what most of them are -- except a DOI,
/// which names a journal article exactly and is looked up on Crossref wherever
/// it is typed; see [`crate::websearch::SearchRequest::for_kind`]. So the
/// shelf is a web page's three facts first, and what a paper is cited by
/// after them: its DOI, volume, issue and pages. The journal is the
/// publication.
fn articles_kind() -> Kind {
    Kind::new(ARTICLE_SLUG, "Articles", "Article")
        .with_icon("\u{1f4f0}")
        .with_verbs(Verbs::new("To read", "Reading", "Read", "read"))
        .with_source("web")
        .with_fields(
            [
                FieldDef::new("publication", "Publication", FieldType::Text),
                FieldDef::new("author", "Author", FieldType::Text),
                FieldDef::new("url", "Address", FieldType::Url),
            ]
            .into_iter()
            .chain(citation_fields())
            .collect(),
        )
}

/// What a journal article is cited by, beyond where and by whom: the fields
/// the Articles shelf gained at revision 4.
fn citation_fields() -> [FieldDef; 4] {
    [
        FieldDef::new("doi", "DOI", FieldType::Text).with_placeholder("10.1038/nature14539"),
        FieldDef::new("volume", "Volume", FieldType::Text),
        FieldDef::new("issue", "Issue", FieldType::Text),
        FieldDef::new("pages", "Pages", FieldType::Text).with_placeholder("436-444"),
    ]
}

/// Recipes: what a dish is, and how to make it.
///
/// Looked up on the plain web, because there is no catalogue of recipes that
/// needs no key -- and because a recipe *page* is the best catalogue there
/// is. Nearly every one carries the recipe as structured data for search
/// engines, which is where the ingredients and the method come from when
/// one is picked; see `websearch::sources::page`.
fn recipes_kind() -> Kind {
    Kind::new("recipe", "Recipes", "Recipe")
        .with_icon("\u{1f957}")
        .with_verbs(Verbs::new("To cook", "Cooking", "Cooked", "cooked"))
        .with_source("web")
        .with_fields(vec![
            course_field(),
            cuisine_field(),
            FieldDef::new("serves", "Serves", FieldType::Number),
            FieldDef::new("time", "Time (min)", FieldType::Number),
            FieldDef::new("source", "From", FieldType::Text),
            FieldDef::new("url", "Address", FieldType::Url),
            ingredients_field("200g spaghetti\n2 eggs"),
            method_field(),
        ])
}

/// Which part of a meal. First on the Recipes shelf, for the reason a
/// place's type is first on Places: it is what a shelf holding a soup and a
/// cake is searched by.
fn course_field() -> FieldDef {
    FieldDef::new("course", "Course", FieldType::Text)
        .with_placeholder("Main, dessert, baking…")
        .with_suggestions(&[
            "Breakfast",
            "Starter",
            "Main",
            "Side",
            "Salad",
            "Soup",
            "Dessert",
            "Baking",
            "Snack",
            "Sauce",
        ])
}

fn cuisine_field() -> FieldDef {
    FieldDef::new("cuisine", "Cuisine", FieldType::Text).with_placeholder("Italian, Thai…")
}

/// What goes in. Shared by recipes and drinks, under one key, so a lookup
/// that reads a recipe page fills either shelf the same way.
fn ingredients_field(example: &str) -> FieldDef {
    FieldDef::new("ingredients", "Ingredients", FieldType::List).with_placeholder(example)
}

/// How it is made, one step to a line.
fn method_field() -> FieldDef {
    FieldDef::new("method", "Method", FieldType::List).with_placeholder("One step to a line")
}

/// Drinks: the beer you liked at the pub, the whisky you are working
/// through, the cocktail you want to get right.
///
/// One shelf rather than a shelf each, with the *type* as its first field,
/// on the precedent Places set: a person thinks of "something to drink" and
/// then of what sort, and a beer and a negroni are rated, revisited and
/// recommended in exactly the same way. A cocktail's ingredients and method
/// sit on the same shelf as a bottle's ABV and origin, and whichever do not
/// apply are simply left empty.
///
/// Looked up on Wikipedia, which has an article with a picture for every
/// classic cocktail and every distillery and brewery of note -- and when it
/// does not, the open web behind it, where a cocktail's recipe page is read
/// the way a recipe's is.
fn drinks_kind() -> Kind {
    Kind::new("drink", "Drinks", "Drink")
        .with_icon("\u{1f379}")
        .with_verbs(Verbs::new("To try", "On hand", "Tried", "tried"))
        .with_source("wikipedia")
        .with_fields(vec![
            drink_type_field(),
            FieldDef::new("style", "Style", FieldType::Text)
                .with_placeholder("IPA, single malt, sour…"),
            FieldDef::new("abv", "ABV (%)", FieldType::Number),
            FieldDef::new("origin", "Origin", FieldType::Text)
                .with_placeholder("Islay, Belgium, Kentucky…"),
            ingredients_field("50ml gin\n25ml lemon juice"),
            method_field(),
        ])
}

/// What sort of drink it is. Offered, never enforced: somebody's kombucha
/// is a drink this list did not think of.
fn drink_type_field() -> FieldDef {
    FieldDef::new("type", "Type", FieldType::Text)
        .with_placeholder("Beer, whiskey, cocktail…")
        .with_suggestions(&[
            "Beer",
            "Cider",
            "Wine",
            "Whiskey",
            "Gin",
            "Rum",
            "Tequila",
            "Vodka",
            "Brandy",
            "Liqueur",
            "Sake",
            "Cocktail",
            "Mocktail",
            "Coffee",
            "Tea",
            "Soft drink",
        ])
}

/// The slug of the shelf of people. What keeping in touch reads, and what a
/// shelf has to be called underneath for it to be read.
pub const CONTACT_SLUG: &str = "contact";

/// The slug of the shelf of articles: what the Feed files a story on, and where
/// a PDF that carries a DOI is put.
pub const ARTICLE_SLUG: &str = "article";

/// The slug of the shelf of books: where a document of no other kind is put.
pub const BOOK_SLUG: &str = "book";

/// The slug of the shelf of audiobooks: where a recording that is a book read
/// aloud is put.
pub const AUDIOBOOK_SLUG: &str = "audiobook";

/// The slug of the shelf of podcasts, and of music.
pub const PODCAST_SLUG: &str = "podcast";
pub const MUSIC_SLUG: &str = "music";

/// [`Item::source`] for an item made from a file in the files folder, whose
/// title, authors and blurb are what the file says about itself. Not a
/// [`Source`](crate::websearch::Source): nothing was looked up, and it is not
/// the person's own writing either -- a file may have come from anywhere.
pub const FILE_SOURCE: &str = "file";

fn circle_field() -> FieldDef {
    use crate::keepintouch as k;
    FieldDef::new(k::FACT_CIRCLE, "Circle", FieldType::Text)
        .with_placeholder("Sets how often to keep in touch")
        .with_suggestions(&[k::CIRCLE_INNER, k::CIRCLE_CLOSE, k::CIRCLE_OCCASIONAL])
}

fn every_days_field() -> FieldDef {
    FieldDef::new(crate::keepintouch::FACT_EVERY_DAYS, "Or every (days)", FieldType::Number)
        .with_placeholder("Their circle's; 0 for never")
}

fn aliases_field() -> FieldDef {
    FieldDef::new(crate::keepintouch::FACT_ALIASES, "Also known as", FieldType::List)
        .with_placeholder("Amma\nMum")
}

fn celebrates_field() -> FieldDef {
    FieldDef::new(crate::keepintouch::FACT_CELEBRATES, "Celebrates", FieldType::List)
        .with_placeholder("Diwali\nChristmas")
}

fn key_dates_field() -> FieldDef {
    FieldDef::new(crate::keepintouch::FACT_KEY_DATES, "Dates to remember", FieldType::List)
        .with_placeholder("Anniversary: 2015-06-21")
}

/// People. A shelf like any other — a log row is a catch-up, a note is a
/// note — except that nothing on it is ever looked up. See [`NO_SOURCE`].
fn contacts_kind() -> Kind {
    Kind::new(CONTACT_SLUG, "Contacts", "Contact")
        .with_icon("\u{1f464}")
        .with_verbs(Verbs::new("To meet", "In touch", "Met", "met"))
        .with_source(NO_SOURCE)
        .with_fields(vec![
            FieldDef::new("relationship", "How you know them", FieldType::Text)
                .with_placeholder("Friend, colleague, neighbour…")
                .with_suggestions(&["Family", "Friend", "Colleague", "Neighbour", "Client"]),
            circle_field(),
            every_days_field(),
            FieldDef::new("email", "Email", FieldType::Text),
            FieldDef::new("phone", "Telephone", FieldType::Text),
            FieldDef::new("birthday", "Birthday", FieldType::Date),
            FieldDef::new("company", "Works at", FieldType::Text),
            FieldDef::new("address", "Address", FieldType::Multiline),
            FieldDef::new("url", "Website", FieldType::Url),
            aliases_field(),
            celebrates_field(),
            key_dates_field(),
        ])
}

/// Which [`default_kinds`] a library has been brought up to.
///
/// Bump it, and add a step to [`upgrade_kinds`], whenever a change to the
/// seeded shelves should reach a vault that was seeded before it. A vault
/// seeded from scratch is already current and never runs a step.
///
/// 1. Films became Movies, Series became TV Shows, Places gained a type,
///    and a Contacts shelf was added.
/// 2. Recipes gained a course, a cuisine, ingredients and a method, and a
///    Drinks shelf was added.
/// 3. Contacts gained what keeping in touch asks of a card: a circle, how often
///    if not the circle's, other names, what they celebrate, and dates of theirs.
/// 4. Articles gained what a journal article is cited by: its DOI, volume,
///    issue and pages.
/// 5. An Audiobooks shelf was added, for recordings of books read aloud.
pub const LIBRARY_REVISION: u32 = 5;

/// Bring an existing library's shelves up to [`LIBRARY_REVISION`]. Returns
/// the shelves to write — every one, stamped — or nothing when the library
/// is already current.
///
/// Each step changes only what still looks the way the application left it.
/// A shelf somebody renamed keeps their name; a Places shelf that already
/// has a type keeps it. And a step runs once: a Contacts or Drinks shelf
/// deleted after the upgrade stays deleted, for the reason
/// [`Vault::seed_library`](crate::Vault::seed_library) gives. The one way to
/// run it twice is to delete every shelf it stamped, and then the only things
/// it can bring back are the shelves it added.
pub fn upgrade_kinds(mut kinds: Vec<Kind>) -> Vec<Kind> {
    let revision = kinds.iter().map(|k| k.revision).max().unwrap_or(0);
    if kinds.is_empty() || revision >= LIBRARY_REVISION {
        return Vec::new();
    }

    if revision < 1 {
        for kind in kinds.iter_mut().filter(|k| k.builtin) {
            match (kind.slug.as_str(), kind.name.as_str(), kind.singular.as_str()) {
                ("film", "Films", "Film") => {
                    kind.name = "Movies".into();
                    kind.singular = "Movie".into();
                }
                ("series", "Series", "Series") => {
                    kind.name = "TV Shows".into();
                    kind.singular = "TV show".into();
                }
                ("place", ..) if !kind.fields.iter().any(|f| f.key == "type") => {
                    kind.fields.insert(0, place_type_field());
                }
                _ => {}
            }
        }
        if !kinds.iter().any(|k| k.slug == CONTACT_SLUG) {
            push_shelf(&mut kinds, contacts_kind());
        }
    }

    if revision < 2 {
        // The fields a recipe was missing, wherever the shelf has got to:
        // the two short ones at the head of the panel, the two lists after
        // whatever is already there. A field somebody already added under
        // the same key -- their own Ingredients -- is theirs and stays.
        for kind in kinds.iter_mut().filter(|k| k.builtin && k.slug == "recipe") {
            for (at, field) in [(0, course_field()), (1, cuisine_field())] {
                if !kind.fields.iter().any(|f| f.key == field.key) {
                    kind.fields.insert(at.min(kind.fields.len()), field);
                }
            }
            for field in [ingredients_field("200g spaghetti\n2 eggs"), method_field()] {
                if !kind.fields.iter().any(|f| f.key == field.key) {
                    kind.fields.push(field);
                }
            }
        }
        // A shelf of drinks somebody already made for themselves -- made in
        // the sidebar, it would be called `drinks` -- is the shelf; a second
        // one beside it would be the application arguing.
        let has_drinks = kinds.iter().any(|k| {
            matches!(k.slug.as_str(), "drink" | "drinks") || k.name.eq_ignore_ascii_case("drinks")
        });
        if !has_drinks {
            push_shelf(&mut kinds, drinks_kind());
        }
    }

    if revision < 3 {
        // The two short fields beside how you know them, where they are read
        // together; the lists after whatever is already there. A field
        // somebody already added under the same key is theirs and stays.
        for kind in kinds.iter_mut().filter(|k| k.builtin && k.slug == CONTACT_SLUG) {
            let mut at = kind.fields.iter().position(|f| f.key == "relationship").map(|i| i + 1);
            for field in [circle_field(), every_days_field()] {
                if !kind.fields.iter().any(|f| f.key == field.key) {
                    let here = at.unwrap_or(kind.fields.len());
                    kind.fields.insert(here, field);
                    at = at.map(|i| i + 1);
                }
            }
            for field in [aliases_field(), celebrates_field(), key_dates_field()] {
                if !kind.fields.iter().any(|f| f.key == field.key) {
                    kind.fields.push(field);
                }
            }
        }
    }

    if revision < 4 {
        // The four a paper is cited by, after whatever the shelf already has.
        // A field somebody already added under the same key is theirs and
        // stays. A shelf that is not Articles, or not seeded, is not touched:
        // there is nothing to add to one somebody deleted.
        for kind in kinds.iter_mut().filter(|k| k.builtin && k.slug == ARTICLE_SLUG) {
            for field in citation_fields() {
                if !kind.fields.iter().any(|f| f.key == field.key) {
                    kind.fields.push(field);
                }
            }
        }
    }

    if revision < 5 {
        // A shelf somebody already made for audiobooks -- made in the
        // sidebar it would be called `audiobooks` -- is the shelf; a second
        // one beside it would be the application arguing.
        let has_audiobooks = kinds.iter().any(|k| {
            matches!(k.slug.as_str(), "audiobook" | "audiobooks")
                || k.name.eq_ignore_ascii_case("audiobooks")
        });
        if !has_audiobooks {
            push_shelf(&mut kinds, audiobooks_kind());
        }
    }

    let now = Timestamp::now();
    for kind in &mut kinds {
        if kind.revision < LIBRARY_REVISION {
            kind.revision = LIBRARY_REVISION;
            kind.updated_at = now;
        }
    }
    kinds
}

/// Add a seeded shelf to a library that already has some: at the foot of the
/// sidebar rather than on top of somebody's Books, in the next colour along.
fn push_shelf(kinds: &mut Vec<Kind>, mut kind: Kind) {
    kind.builtin = true;
    kind.sort_order = kinds.iter().map(|k| k.sort_order).max().unwrap_or(0) + 1;
    kind.color = DEFAULT_KIND_COLORS[kinds.len() % DEFAULT_KIND_COLORS.len()].into();
    kinds.push(kind);
}

// ── Items ────────────────────────────────────────────────────────────────

/// Where an item is in its life.
///
/// A closed set, unlike [`Kind`], and for the reason given in the module
/// docs: this is the axis every cross-kind question is asked along. What a
/// kind gets to decide is the *word* — see [`Verbs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum ItemStatus {
    /// Noted down. The whole point of the app: somewhere to put a
    /// recommendation before it evaporates.
    #[default]
    Wishlist,
    /// Reading it, watching it, playing it, now.
    Active,
    /// Started and set aside. Distinct from [`Abandoned`](Self::Abandoned):
    /// you mean to come back to this one.
    Paused,
    Done,
    /// Given up on. Kept rather than deleted, because "I tried it and it was
    /// not for me" is the answer you want the next time somebody recommends
    /// it, and a deleted row cannot give it.
    Abandoned,
}

impl ItemStatus {
    /// Left to right, as the shelf's filter bar draws them.
    pub const ALL: [ItemStatus; 5] = [
        ItemStatus::Wishlist,
        ItemStatus::Active,
        ItemStatus::Paused,
        ItemStatus::Done,
        ItemStatus::Abandoned,
    ];

    /// Is this still something you intend to get to? `Abandoned` is not.
    pub fn is_open(self) -> bool {
        matches!(self, ItemStatus::Wishlist | ItemStatus::Active | ItemStatus::Paused)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ItemStatus::Wishlist => "wishlist",
            ItemStatus::Active => "active",
            ItemStatus::Paused => "paused",
            ItemStatus::Done => "done",
            ItemStatus::Abandoned => "abandoned",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == s)
    }
}

/// Somebody else's score, as a source gave it.
///
/// Normalised to `0..=100` on the way in so that four stars from one site
/// and 82% from another can sit on the same row and be compared. `count`
/// carries how many people it is an average of, because 9.4 from eleven
/// people is a different fact from 9.4 from eleven thousand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ExternalRating {
    /// Who said so: "Open Library", "iTunes".
    pub source: String,
    /// `0..=100`.
    pub score: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(default)]
    pub url: String,
}

/// A link kept beside an item: where it was found, where to buy it, where
/// the recipe actually is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub label: String,
    pub url: String,
}

/// How far through you are.
///
/// `unit` is copied from the [`Kind`] at the moment progress is first
/// recorded rather than read from it live, so that changing a kind from
/// pages to minutes does not silently relabel every book on the shelf.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub position: u32,
    /// The finishing line, if it is known. A series you are watching as it
    /// airs has no total, and guessing one would be worse than saying
    /// "episode 6" and nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
    pub unit: String,
}

impl Progress {
    pub fn new(position: u32, total: Option<u32>, unit: impl Into<String>) -> Self {
        Self { position, total, unit: unit.into() }
    }

    /// Fraction done in `0.0..=1.0`, or `None` when there is no total to be
    /// a fraction of.
    pub fn fraction(&self) -> Option<f32> {
        match self.total {
            Some(total) if total > 0 => Some((self.position as f32 / total as f32).clamp(0.0, 1.0)),
            _ => None,
        }
    }
}

/// One thing you are interested in.
///
/// Every field except `title` and `kind_id` is optional in practice, because
/// the fastest way to add something is to type its name and press Enter and
/// let the metadata arrive later — or never.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: ItemId,
    pub kind_id: KindId,
    pub title: String,
    /// A subtitle, a tagline, the name of the series a book is book three of.
    #[serde(default)]
    pub subtitle: String,
    /// Author, director, artist, developer, chef. One field rather than one
    /// per kind: it is what the card prints under the title and what the eye
    /// scans a shelf for, and a kind that wants finer distinctions has
    /// [`Kind::fields`] for them.
    #[serde(default)]
    pub creator: String,
    /// Publication or release year. Signed, because history did not start in
    /// 1970 and a place can be older than that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i16>,
    #[serde(default)]
    pub status: ItemStatus,
    /// Yours, `0..=100`. See [`stars`] for the conversion the interface uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    /// Always written, even when empty -- as are `facts` and `links`.
    ///
    /// The interface reads these three as a list or a map without asking
    /// whether they are there, and they are empty on exactly the items a
    /// lookup found nothing for. Leaving them out of the JSON when empty
    /// made every such card throw while drawing, so a film nothing online
    /// had heard of was on the shelf and nowhere on the screen.
    #[serde(default)]
    pub external: Vec<ExternalRating>,
    /// The cover, downloaded into the vault's blob store. See the module
    /// docs for why it is not a URL the webview loads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<BlobId>,
    /// Where the cover came from, kept so it can be fetched again if the
    /// blob is ever collected — and so the interface can say "no picture
    /// yet" rather than "no picture" while one is on its way.
    #[serde(default)]
    pub cover_url: String,
    /// The blurb, as a metadata source wrote it. Never edited by the app;
    /// what *you* think goes in `notes`, and keeping the two apart is what
    /// lets a re-fetch replace one without touching the other.
    #[serde(default)]
    pub summary: String,
    /// Your notes. Plain text, for the reason a task's are: it keeps capture
    /// quick and keeps the shelf out of the attachment garbage collector.
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// What this is on the shelf *for*, if it is for anything.
    ///
    /// The book you are reading because of a goal, rather than the twenty
    /// you are reading because you like reading. Set on few items, and the
    /// reason "read twelve books this year" can be a goal with no project
    /// and no task anywhere near it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<Purpose>,
    /// The kind's extra fields, keyed by [`FieldDef::key`].
    ///
    /// A `BTreeMap` rather than a `HashMap` so the serialised form is stable:
    /// two saves of an unchanged item produce identical bytes, which is what
    /// keeps a conflict check honest and a backup diff readable.
    #[serde(default)]
    pub facts: BTreeMap<String, String>,
    #[serde(default)]
    pub links: Vec<Link>,
    /// The thing itself, when it is a file: the book's EPUB, the article's
    /// PDF, kept in the files folder like any other file and referred to by
    /// id. The first is the one the reader opens and the assistant reads
    /// when somebody asks about the item; the rest are other copies or
    /// what came with it. Always written, like `external`.
    #[serde(default)]
    pub files: Vec<FileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// Starred. The same affordance a journal entry has, meaning the same
    /// thing: this one, out of all of them.
    #[serde(default)]
    pub favourite: bool,
    /// When you started and finished, as *dates you chose*.
    ///
    /// Denormalised from the log on purpose. The log is the truth and a
    /// re-read adds to it; these two are the summary the card prints and the
    /// shelf sorts on, and computing them from an unbounded list of entries
    /// on every draw is what a "started" column exists to avoid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_on: Option<Date>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_on: Option<Date>,
    /// Which metadata source filled this in, by
    /// [`Source`](crate::websearch::Source) slug. Empty for something typed
    /// in by hand, which is most of them.
    #[serde(default)]
    pub source: String,
    /// Manual ordering within a shelf; ties broken by the query's sort.
    #[serde(default)]
    pub sort_order: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Item {
    pub fn new(kind_id: KindId, title: impl Into<String>) -> Self {
        let now = Timestamp::now();
        Self {
            id: ItemId::new(),
            kind_id,
            title: title.into(),
            subtitle: String::new(),
            creator: String::new(),
            year: None,
            status: ItemStatus::Wishlist,
            rating: None,
            external: Vec::new(),
            cover: None,
            cover_url: String::new(),
            summary: String::new(),
            notes: String::new(),
            tags: Vec::new(),
            purpose: None,
            facts: BTreeMap::new(),
            links: Vec::new(),
            files: Vec::new(),
            progress: None,
            favourite: false,
            started_on: None,
            finished_on: None,
            source: String::new(),
            sort_order: 0,
            created_at: now,
            updated_at: now,
        }
    }

    /// Move to `status`, keeping the two denormalised dates honest.
    ///
    /// Only ever *fills in* a blank date; it never overwrites one you set.
    /// Marking a book done on the day you happen to be tidying the shelf
    /// should not rewrite the day you actually finished it.
    pub fn set_status(&mut self, status: ItemStatus, today: Date) {
        self.status = status;
        match status {
            ItemStatus::Active if self.started_on.is_none() => self.started_on = Some(today),
            ItemStatus::Done => {
                self.started_on.get_or_insert(today);
                self.finished_on.get_or_insert(today);
            }
            // Back to the wishlist is a decision that this was never started,
            // so the dates go with it -- otherwise an item bounced through
            // "done" by a misclick keeps a finish date it never earned.
            ItemStatus::Wishlist => {
                self.started_on = None;
                self.finished_on = None;
            }
            _ => {}
        }
        self.touch();
    }

    /// Record where you have got to.
    ///
    /// The unit is the one the item already carries, falling back to
    /// `shelf_unit` -- copied onto the item rather than read live, see
    /// [`Progress`], which explains why changing a shelf from pages to
    /// minutes must not relabel four hundred books. A `total` left unsaid
    /// keeps whatever total was already there. Recording progress on
    /// something you had only wished for is you saying you have started it.
    ///
    /// One function for the interface's `set_item_progress` and the
    /// assistant's `update_item` both, so the two cannot drift apart.
    pub fn set_progress(
        &mut self,
        position: u32,
        total: Option<u32>,
        shelf_unit: impl FnOnce() -> String,
        today: Date,
    ) {
        let unit = match &self.progress {
            Some(p) if !p.unit.is_empty() => p.unit.clone(),
            _ => shelf_unit(),
        };
        let total = total.or_else(|| self.progress.as_ref().and_then(|p| p.total));
        self.progress = Some(Progress::new(position, total, unit));
        if self.status == ItemStatus::Wishlist {
            self.set_status(ItemStatus::Active, today);
        }
        self.touch();
    }

    /// The best guess at a headline byline: the creator, then the year.
    pub fn byline(&self) -> String {
        match (self.creator.trim(), self.year) {
            ("", None) => String::new(),
            ("", Some(y)) => y.to_string(),
            (c, None) => c.to_string(),
            (c, Some(y)) => format!("{c} \u{00b7} {y}"),
        }
    }

    /// Everything worth matching a text filter against.
    pub fn searchable_text(&self) -> String {
        let mut out = String::with_capacity(128);
        for part in [
            self.title.as_str(),
            self.subtitle.as_str(),
            self.creator.as_str(),
            self.summary.as_str(),
            self.notes.as_str(),
        ] {
            out.push_str(part);
            out.push('\n');
        }
        for tag in &self.tags {
            out.push_str(tag);
            out.push('\n');
        }
        // Facts are searchable too: "the Thai place on Mill Road" is a
        // question about an address, and an address is a fact.
        for value in self.facts.values() {
            out.push_str(value);
            out.push('\n');
        }
        out
    }
}

impl Timestamped for Item {
    fn touch(&mut self) {
        self.updated_at = Timestamp::now();
    }
}

// ── Items from files ─────────────────────────────────────────────────────

/// The longest title taken from a file's own metadata, in characters. A PDF's
/// information dictionary is whatever a tool wrote there, and one of them wrote
/// an abstract.
const MAX_FILE_TITLE_CHARS: usize = 300;

/// Which shelf a document goes on when nobody said.
///
/// A PDF that carries a DOI is a journal article, so it goes to Articles; an
/// EPUB is a book, and so is anything else, which is the shelf a person
/// reading for its own sake most often means. Shelves are found by what they
/// are underneath -- the slug, or the name a person gave it by hand before
/// there was a built-in one, as [`upgrade_kinds`] finds a Drinks shelf -- and
/// a library that has none of them puts the document on its first visible
/// shelf, rather than refusing: it is somebody's own arrangement, and a shelf
/// that says "no" is more trouble than one that is not quite right.
///
/// `kinds` is in sidebar order, as [`Vault::kinds`](crate::Vault::kinds)
/// gives it.
pub fn shelf_for_document<'a>(
    kinds: &'a [Kind],
    format: DocFormat,
    meta: &DocMeta,
) -> Option<&'a Kind> {
    let article = format == DocFormat::Pdf && doi_in(meta).is_some();
    let wanted: &[(&str, &str)] = if article {
        &[(ARTICLE_SLUG, "articles"), (BOOK_SLUG, "books")]
    } else {
        &[(BOOK_SLUG, "books")]
    };
    wanted
        .iter()
        .find_map(|(slug, plural)| {
            kinds.iter().find(|k| {
                k.slug == *slug || k.slug == *plural || k.name.eq_ignore_ascii_case(plural)
            })
        })
        .or_else(|| kinds.iter().find(|k| k.visible))
        .or_else(|| kinds.first())
}

/// Which shelf a recording or a film goes on when nobody said: Audiobooks for
/// an audiobook, Podcasts for a podcast, Music for songs, and for a film or a
/// recording of no kind in particular the first of Audiobooks, Podcasts and
/// Music that the library has -- the shelves of things to hear -- else its first
/// visible shelf, for the reason [`shelf_for_document`] gives. A film is the
/// Movies shelf's, found by its slug.
///
/// `kinds` is in sidebar order.
pub fn shelf_for_media<'a>(kinds: &'a [Kind], facts: &MediaFacts) -> Option<&'a Kind> {
    let wanted: &[(&str, &str)] = match facts.kind {
        ContentKind::Audiobook => {
            &[(AUDIOBOOK_SLUG, "audiobooks"), (PODCAST_SLUG, "podcasts"), (BOOK_SLUG, "books")]
        }
        ContentKind::Podcast => &[(PODCAST_SLUG, "podcasts"), (AUDIOBOOK_SLUG, "audiobooks")],
        ContentKind::Music => &[(MUSIC_SLUG, "music")],
        ContentKind::Video => &[("film", "movies"), ("series", "tv shows")],
        ContentKind::Recording | ContentKind::Picture => {
            &[(PODCAST_SLUG, "podcasts"), (AUDIOBOOK_SLUG, "audiobooks"), (MUSIC_SLUG, "music")]
        }
    };
    wanted
        .iter()
        .find_map(|(slug, plural)| {
            kinds.iter().find(|k| {
                k.slug == *slug || k.slug == *plural || k.name.eq_ignore_ascii_case(plural)
            })
        })
        .or_else(|| kinds.iter().find(|k| k.visible))
        .or_else(|| kinds.first())
}

/// An identifier of `scheme` in what a file says about itself: `isbn` in
/// `isbn:9780141439518`, without the scheme.
fn identifier<'a>(meta: &'a DocMeta, scheme: &str) -> Option<&'a str> {
    meta.identifiers.iter().find_map(|id| {
        let (head, value) = id.split_once(':')?;
        (head.trim().eq_ignore_ascii_case(scheme) && !value.trim().is_empty())
            .then_some(value.trim())
    })
}

/// The DOI a file names, if it names one. Read as a DOI is read anywhere else
/// ([`doi_of`]), so an identifier that is not one is not.
pub fn doi_in(meta: &DocMeta) -> Option<String> {
    identifier(meta, "doi").and_then(doi_of)
}

/// A title a program left behind rather than somebody wrote: what a word
/// processor puts in a PDF it was never told the title of.
fn is_placeholder_title(title: &str) -> bool {
    let lower = title.trim().to_lowercase();
    lower.is_empty()
        || matches!(lower.as_str(), "untitled" | "untitled document" | "title" | "document")
        || lower.starts_with("microsoft word")
        || lower.starts_with("microsoft powerpoint")
        || [".doc", ".docx", ".pdf", ".tex", ".dvi", ".indd", ".ppt", ".pptx", ".odt"]
            .iter()
            .any(|ext| lower.ends_with(ext))
}

/// A document's file name without its extension, for what has no title of its
/// own. A name that does not end in one of the formats read is left whole:
/// "Dr. Strangelove" has no extension to take off.
fn file_stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() && DocFormat::of_name(name).is_some() => stem,
        _ => name,
    }
}

/// A new item for a document in the files folder, filled in from what the
/// document says about itself -- an EPUB's package metadata, a PDF's
/// information and the DOI printed on its first page. Not saved, and without
/// a cover: finding one is the caller's, which has the file's bytes.
///
/// The title is the file's own, unless it is empty or a program's leftover
/// ([`is_placeholder_title`]), in which case it is the file's name without its
/// extension. Authors are joined as a lookup joins them. Only the facts `kind`
/// has a field for are kept -- an ISBN on Books, a DOI on Articles -- for the
/// reason [`websearch::apply`](crate::websearch::apply) gives. The item is on
/// the wishlist with nothing read, and names `file` first in
/// [`Item::files`], which is the copy the reader opens.
///
/// Its [`source`](Item::source) is [`FILE_SOURCE`]: everything here is
/// somebody else's writing, and the assistant is told so when it reads the item.
pub fn item_from_document(kind: &Kind, file: FileId, file_name: &str, meta: &DocMeta) -> Item {
    let own = plain_text(&meta.title);
    let title: String = if is_placeholder_title(&own) {
        match file_stem(file_name).trim() {
            "" => "Untitled document".to_string(),
            stem => stem.chars().take(MAX_FILE_TITLE_CHARS).collect(),
        }
    } else {
        own.chars().take(MAX_FILE_TITLE_CHARS).collect()
    };

    let mut item = Item::new(kind.id, title);
    let authors: Vec<String> =
        meta.authors.iter().map(|a| plain_text(a)).filter(|a| !a.is_empty()).collect();
    item.creator = join_authors(&authors);
    item.year = year_from_text(&meta.published);
    item.summary = trim_summary(&plain_text(&meta.description));
    item.files = vec![file];
    item.source = FILE_SOURCE.to_string();

    let isbn = identifier(meta, "isbn").map(|v| v.replace(['-', ' '], ""));
    for (key, value) in [
        ("author", Some(item.creator.clone())),
        ("publisher", Some(plain_text(&meta.publisher))),
        ("isbn", isbn),
        ("doi", doi_in(meta)),
    ] {
        let Some(value) = value.filter(|v| !v.trim().is_empty()) else { continue };
        if kind.fields.iter().any(|f| f.key == key) {
            item.facts.insert(key.to_string(), value);
        }
    }
    item
}

/// A new item for a recording or a film in the files folder, filled in from
/// its tags: not saved, and without a cover (the caller has the file and its
/// picture). The title is the album when the file is a part of an audiobook
/// and the album is tagged -- "Chapter 3" is no title for a book -- else the
/// file's own title, else its name without the extension. The creator is the
/// tagged author or artist; the summary its description; the year its date.
/// Only the facts `kind` has a field for are kept.
///
/// Its [`source`](Item::source) is [`FILE_SOURCE`]: tags are somebody else's
/// words, like a document's title.
pub fn item_from_media(
    kind: &Kind,
    file: FileId,
    file_name: &str,
    meta: &DocMeta,
    facts: &MediaFacts,
) -> Item {
    let album = plain_text(&facts.album);
    let own = plain_text(&meta.title);
    let named = if facts.kind == ContentKind::Audiobook && !album.is_empty() {
        album
    } else if !is_placeholder_title(&own) {
        own
    } else {
        String::new()
    };
    let title: String = if named.is_empty() {
        let stem = match file_name.rsplit_once('.') {
            Some((stem, _)) if !stem.trim().is_empty() => stem,
            _ => file_name,
        };
        match stem.trim() {
            "" => "Untitled recording".to_string(),
            stem => stem.chars().take(MAX_FILE_TITLE_CHARS).collect(),
        }
    } else {
        named.chars().take(MAX_FILE_TITLE_CHARS).collect()
    };

    let mut item = Item::new(kind.id, title);
    let authors: Vec<String> =
        meta.authors.iter().map(|a| plain_text(a)).filter(|a| !a.is_empty()).collect();
    item.creator = join_authors(&authors);
    item.year = year_from_text(&meta.published);
    item.summary = trim_summary(&plain_text(&meta.description));
    item.files = vec![file];
    item.source = FILE_SOURCE.to_string();

    for (key, value) in [
        ("author", item.creator.clone()),
        ("artist", item.creator.clone()),
        ("genre", plain_text(&facts.genre)),
    ] {
        if !value.trim().is_empty() && kind.fields.iter().any(|f| f.key == key) {
            item.facts.insert(key.to_string(), value);
        }
    }
    item
}

// ── The log ──────────────────────────────────────────────────────────────

/// What sort of thing happened.
///
/// The set is short on purpose. A log is meant to be written in passing —
/// one tap on a card — and an app that first asks you to classify the event
/// is an app whose log stays empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum LogEvent {
    Started,
    /// Got somewhere: page 143, episode 4. Carries
    /// [`LogEntry::position`].
    Progress,
    /// Finished it. This is the row "what did I watch in March" counts.
    #[default]
    Finished,
    /// Went back to it — a re-read, a second visit, the album you have had
    /// on all week. Distinct from a second `Finished` so that "how many
    /// times" and "when did I first" are both answerable.
    Revisited,
    /// A thought, on a day, attached to nothing else.
    Note,
    /// Set aside or given up. Kept in the log because *when* you stopped is
    /// as much a fact as when you started.
    Stopped,
    /// In touch with a person on the Contacts shelf: a call, a message, a
    /// coffee. Its own event rather than `Revisited`, because a catch-up is
    /// not a completion: a goal of "finish 24 things this year" must not go
    /// up every time somebody emails their mother. See
    /// [`crate::keepintouch`].
    Contact,
}

impl LogEvent {
    pub const ALL: [LogEvent; 7] = [
        LogEvent::Started,
        LogEvent::Progress,
        LogEvent::Finished,
        LogEvent::Revisited,
        LogEvent::Note,
        LogEvent::Stopped,
        LogEvent::Contact,
    ];

    /// Does this row mean "I got to the end of it"? Both of the ones that
    /// do, so a count of them is a count of times through.
    pub fn is_completion(self) -> bool {
        matches!(self, LogEvent::Finished | LogEvent::Revisited)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LogEvent::Started => "started",
            LogEvent::Progress => "progress",
            LogEvent::Finished => "finished",
            LogEvent::Revisited => "revisited",
            LogEvent::Note => "note",
            LogEvent::Stopped => "stopped",
            LogEvent::Contact => "contact",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|event| event.as_str() == s)
    }
}

/// How a catch-up with somebody happened.
///
/// A closed set for the reason [`ItemStatus`] is one: "how long since I last
/// spoke to anyone on the phone" is a question asked across people, and free
/// text would make "call", "phone" and "rang" three answers to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Via {
    Call,
    Video,
    /// A text, a chat, a voice note: anything typed into somebody's phone.
    Message,
    Email,
    InPerson,
    Other,
}

impl Via {
    pub const ALL: [Via; 6] =
        [Via::Call, Via::Video, Via::Message, Via::Email, Via::InPerson, Via::Other];

    /// The wire spelling. Also what a tool's argument and a model's answer use.
    pub fn as_str(self) -> &'static str {
        match self {
            Via::Call => "call",
            Via::Video => "video",
            Via::Message => "message",
            Via::Email => "email",
            Via::InPerson => "inPerson",
            Via::Other => "other",
        }
    }

    /// Words for it in a sentence that begins "last caught up".
    pub fn phrase(self) -> &'static str {
        match self {
            Via::Call => "by phone",
            Via::Video => "on a video call",
            Via::Message => "by message",
            Via::Email => "by email",
            Via::InPerson => "in person",
            Via::Other => "",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|via| via.as_str().eq_ignore_ascii_case(s.trim()))
    }
}

/// Where a log row came from, when something other than the person typed it.
///
/// What makes logging automatically safe to repeat: a row that already names
/// its source for that person is not written again, however many times the
/// entry is edited or the pass runs. It is also what a card links back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum LogSource {
    /// A journal entry that says so.
    Entry { id: EntryId },
    /// A message sent to them.
    Thread { id: ThreadId },
    /// A meeting they were at.
    Event { id: EventId },
    /// A task to get in touch with them, ticked off.
    Task { id: TaskId },
}

/// One occasion on which you did something about an item.
///
/// See the module docs: this exists so that "what did I read when" has an
/// answer that survives reading the thing twice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: LogId,
    pub item_id: ItemId,
    #[serde(default)]
    pub event: LogEvent,
    /// The day it happened, in `tz`. A civil date rather than an instant:
    /// "I finished it on Tuesday" is what a person knows, and pinning that
    /// to a clock time nobody recorded would be inventing precision.
    pub date: Date,
    /// IANA time zone the date was decided in, so a log written in Tokyo
    /// still reads as the day it was when it was written.
    pub tz: String,
    #[serde(default)]
    pub note: String,
    /// What you thought *at the time*. The item carries your current
    /// verdict; this carries the one you had on the day, and a re-read that
    /// changes your mind leaves both on the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    /// Where you got to, for a [`LogEvent::Progress`] row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    /// How long you spent, if you care to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    /// On a shelf of people, how this catch-up happened. `None` everywhere
    /// else, and on a catch-up nobody said the means of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
    /// What wrote this row, if it was not typed here. See [`LogSource`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<LogSource>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl LogEntry {
    pub fn new(item_id: ItemId, event: LogEvent, date: Date, tz: impl Into<String>) -> Self {
        let now = Timestamp::now();
        Self {
            id: LogId::new(),
            item_id,
            event,
            date,
            tz: tz.into(),
            note: String::new(),
            rating: None,
            position: None,
            minutes: None,
            via: None,
            source: None,
            created_at: now,
            updated_at: now,
        }
    }
}

// ── Ratings ──────────────────────────────────────────────────────────────

/// Turn a stored `0..=100` score into stars out of five.
///
/// Rounded to the nearest half, which is the granularity the interface
/// offers — a five-star control with half steps has ten positions, and ten
/// positions is about as fine as anyone's opinion of a film actually is.
pub fn stars(score: u8) -> f32 {
    let raw = f32::from(score.min(100)) / 20.0;
    (raw * 2.0).round() / 2.0
}

/// The inverse: a half-star position back to the stored scale.
///
/// Exact for every half step, which is what makes the round trip stable —
/// set four and a half stars, reload, and the control is still on four and a
/// half rather than having drifted a pixel.
pub fn from_stars(stars: f32) -> u8 {
    (stars.clamp(0.0, 5.0) * 20.0).round() as u8
}

/// Normalise somebody else's scale onto `0..=100`.
///
/// `max` is what their scale tops out at: 5 for stars, 10 for a points
/// score, 100 for a percentage. A zero or negative `max` is a source we
/// misread, and the honest answer to that is no rating at all rather than a
/// number divided by nothing.
pub fn normalize_rating(score: f64, max: f64) -> Option<u8> {
    if !score.is_finite() || !max.is_finite() || max <= 0.0 || score < 0.0 {
        return None;
    }
    Some(((score / max) * 100.0).round().clamp(0.0, 100.0) as u8)
}

// ── Counts ───────────────────────────────────────────────────────────────

/// What is on one shelf. For the line under its name in the sidebar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KindCount {
    pub kind_id: KindId,
    pub items: u64,
    /// Wishlist, active and paused together: everything still ahead of you.
    pub open: u64,
    pub active: u64,
}

/// Counts for the library sidebar and the year-in-review strip.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct LibraryStats {
    pub kinds: u64,
    pub items: u64,
    pub wishlist: u64,
    pub active: u64,
    pub done: u64,
    /// Log rows meaning "got to the end of it" dated in the current year.
    pub finished_this_year: u64,
    /// Items rated by you, and the mean of those ratings on the stored
    /// `0..=100` scale. Omitted from the mean, not counted as zero, when you
    /// have not rated anything.
    pub rated: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_rating: Option<u8>,
    pub by_kind: Vec<KindCount>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn the_seeded_kinds_are_distinct_and_complete() {
        let kinds = default_kinds();
        let slugs: std::collections::BTreeSet<&str> =
            kinds.iter().map(|k| k.slug.as_str()).collect();
        assert_eq!(slugs.len(), kinds.len(), "two seeded kinds share a slug");
        // The list the brief asked for, by name.
        for want in [
            "book",
            "film",
            "music",
            "game",
            "restaurant",
            "recipe",
            "drink",
            "place",
            "article",
            "contact",
        ] {
            assert!(slugs.contains(want), "no seeded kind for {want}");
        }
        assert!(kinds.iter().all(|k| k.builtin), "seeded kinds should say so");
        assert!(kinds.iter().all(|k| !k.singular.is_empty() && !k.name.is_empty()));
        // Sidebar order is the order of the list, not whatever the ids sort
        // to -- ids are minted in a loop and would order by microsecond.
        assert!(kinds.windows(2).all(|w| w[0].sort_order < w[1].sort_order));
        // A fresh library is already current, so no upgrade step runs on it.
        assert!(kinds.iter().all(|k| k.revision == LIBRARY_REVISION));
        assert!(upgrade_kinds(kinds).is_empty());
    }

    /// What the Articles shelf gained at revision 4.
    const CITATION_KEYS: [&str; 4] = ["doi", "volume", "issue", "pages"];

    /// The shelves as a build at revision 1 left them: no Drinks, a recipe
    /// that was a name, a source, a size and a time, and Articles that
    /// were only a web page's three facts.
    fn revision_one() -> Vec<Kind> {
        let mut kinds: Vec<Kind> = default_kinds()
            .into_iter()
            .filter(|k| !matches!(k.slug.as_str(), "drink" | AUDIOBOOK_SLUG))
            .collect();
        for kind in &mut kinds {
            kind.revision = 1;
            if kind.slug == ARTICLE_SLUG {
                kind.fields.retain(|f| !CITATION_KEYS.contains(&f.key.as_str()));
            }
            if kind.slug == "recipe" {
                kind.fields = vec![
                    FieldDef::new("source", "From", FieldType::Text),
                    FieldDef::new("serves", "Serves", FieldType::Number),
                    FieldDef::new("time", "Time (min)", FieldType::Number),
                    FieldDef::new("url", "Address", FieldType::Url),
                ];
            }
        }
        kinds
    }

    /// The shelves as a build before revision 1 seeded them.
    fn revision_zero() -> Vec<Kind> {
        let mut kinds: Vec<Kind> =
            revision_one().into_iter().filter(|k| k.slug != "contact").collect();
        for kind in &mut kinds {
            kind.revision = 0;
            match kind.slug.as_str() {
                "film" => (kind.name, kind.singular) = ("Films".into(), "Film".into()),
                "series" => (kind.name, kind.singular) = ("Series".into(), "Series".into()),
                "place" => kind.fields.retain(|f| f.key != "type"),
                _ => {}
            }
        }
        kinds
    }

    fn keys(kind: &Kind) -> Vec<&str> {
        kind.fields.iter().map(|f| f.key.as_str()).collect()
    }

    #[test]
    fn contacts_gain_what_keeping_in_touch_reads_in_revision_three() {
        use crate::keepintouch::{FACT_ALIASES, FACT_CELEBRATES, FACT_CIRCLE, FACT_EVERY_DAYS};
        let mut kinds = default_kinds();
        for kind in &mut kinds {
            kind.revision = 2;
            if kind.slug == CONTACT_SLUG {
                kind.fields.retain(|f| {
                    ![FACT_CIRCLE, FACT_EVERY_DAYS, FACT_ALIASES, FACT_CELEBRATES, "key_dates"]
                        .contains(&f.key.as_str())
                });
                // Somebody's own list of what a friend celebrates stays theirs.
                kind.fields.push(FieldDef::new(FACT_CELEBRATES, "Holidays", FieldType::Text));
            }
        }
        let upgraded = upgrade_kinds(kinds);
        let contacts = by_slug(&upgraded, CONTACT_SLUG);
        let keys: Vec<&str> = contacts.fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(&keys[..3], ["relationship", FACT_CIRCLE, FACT_EVERY_DAYS]);
        assert_eq!(keys.iter().filter(|k| **k == FACT_CELEBRATES).count(), 1);
        let theirs = contacts.fields.iter().find(|f| f.key == FACT_CELEBRATES).unwrap();
        assert_eq!(theirs.label, "Holidays");
        assert!(keys.contains(&"key_dates") && keys.contains(&FACT_ALIASES));
        assert!(upgraded.iter().all(|k| k.revision == LIBRARY_REVISION));
    }

    #[test]
    fn a_new_library_has_articles_that_keep_what_a_paper_is_cited_by() {
        let kinds = default_kinds();
        let articles = by_slug(&kinds, ARTICLE_SLUG);
        // One shelf of articles, as the Feed finds it: the web's three facts
        // first, and the web as its source.
        assert_eq!(kinds.iter().filter(|k| k.slug == ARTICLE_SLUG).count(), 1);
        assert_eq!(articles.name, "Articles");
        assert_eq!(articles.source, "web");
        assert_eq!(
            keys(articles),
            ["publication", "author", "url", "doi", "volume", "issue", "pages"]
        );
        assert!(articles.fields.iter().all(|f| f.field_type != FieldType::Number));
        assert_eq!(articles.field_label("doi"), "DOI");
        assert_eq!(articles.field_label("publication"), "Publication");
    }

    #[test]
    fn articles_gain_their_citation_fields_in_revision_four_and_nothing_else_changes() {
        let mut kinds = default_kinds();
        for kind in &mut kinds {
            kind.revision = 3;
            if kind.slug == ARTICLE_SLUG {
                kind.fields.retain(|f| !CITATION_KEYS.contains(&f.key.as_str()));
                // The shelf as somebody had changed it: a label of their own,
                // and a volume field they added before there was one.
                kind.fields[0].label = "Where".into();
                kind.fields.push(FieldDef::new("volume", "Vol.", FieldType::Number));
            }
        }
        let before = kinds.clone();
        let upgraded = upgrade_kinds(kinds);
        assert_eq!(upgraded.len(), before.len(), "no shelf was added or lost");

        let articles = by_slug(&upgraded, ARTICLE_SLUG);
        assert_eq!(
            keys(articles),
            ["publication", "author", "url", "volume", "doi", "issue", "pages"],
            "theirs where they put it, the rest after"
        );
        assert_eq!(articles.field_label("publication"), "Where");
        assert_eq!(articles.field_label("volume"), "Vol.");
        assert_eq!(articles.fields[3].field_type, FieldType::Number, "their field stays theirs");
        assert_eq!(articles.fields[4].placeholder, "10.1038/nature14539");

        for (was, now) in before.iter().zip(&upgraded) {
            assert_eq!(now.revision, LIBRARY_REVISION, "{} was not stamped", was.slug);
            if was.slug != ARTICLE_SLUG {
                assert_eq!(was.fields, now.fields, "{} changed", was.slug);
            }
        }
        assert!(upgrade_kinds(upgraded).is_empty(), "a second run should do nothing");
    }

    #[test]
    fn an_articles_shelf_somebody_made_or_deleted_is_not_argued_with() {
        // Made in the sidebar: not seeded, so not the application's to extend.
        let mut kinds = default_kinds();
        for kind in &mut kinds {
            kind.revision = 3;
            if kind.slug == ARTICLE_SLUG {
                kind.builtin = false;
                kind.fields.retain(|f| !CITATION_KEYS.contains(&f.key.as_str()));
            }
        }
        let upgraded = upgrade_kinds(kinds);
        assert_eq!(keys(by_slug(&upgraded, ARTICLE_SLUG)), ["publication", "author", "url"]);

        // Deleted: said, and not put back.
        let mut kinds: Vec<Kind> =
            default_kinds().into_iter().filter(|k| k.slug != ARTICLE_SLUG).collect();
        for kind in &mut kinds {
            kind.revision = 3;
        }
        let upgraded = upgrade_kinds(kinds);
        assert!(upgraded.iter().all(|k| k.slug != ARTICLE_SLUG));
        assert!(upgraded.iter().all(|k| k.revision == LIBRARY_REVISION));
    }

    fn by_slug<'a>(kinds: &'a [Kind], slug: &str) -> &'a Kind {
        kinds.iter().find(|k| k.slug == slug).unwrap()
    }

    #[test]
    fn an_old_library_is_brought_up_to_date_once() {
        let upgraded = upgrade_kinds(revision_zero());
        assert_eq!(by_slug(&upgraded, "film").name, "Movies");
        assert_eq!(by_slug(&upgraded, "film").singular, "Movie");
        assert_eq!(by_slug(&upgraded, "series").name, "TV Shows");
        assert_eq!(by_slug(&upgraded, "place").fields[0].key, "type");

        let contacts = by_slug(&upgraded, "contact");
        assert!(contacts.builtin);
        assert!(!contacts.looks_things_up());
        // Every later step runs on a library that missed them all.
        assert!(by_slug(&upgraded, "drink").builtin);
        assert!(keys(by_slug(&upgraded, "recipe")).contains(&"ingredients"));
        assert!(keys(by_slug(&upgraded, ARTICLE_SLUG)).contains(&"doi"));
        // Added at the foot of the sidebar, not on top of Books, and in the
        // order the steps added them.
        let added = ["contact", "drink", AUDIOBOOK_SLUG];
        let foot = upgraded.iter().filter(|k| !added.contains(&k.slug.as_str()));
        assert!(foot.clone().all(|k| k.sort_order < contacts.sort_order));
        assert!(contacts.sort_order < by_slug(&upgraded, "drink").sort_order);
        assert!(
            by_slug(&upgraded, "drink").sort_order < by_slug(&upgraded, AUDIOBOOK_SLUG).sort_order
        );
        assert!(by_slug(&upgraded, AUDIOBOOK_SLUG).builtin);

        assert!(upgraded.iter().all(|k| k.revision == LIBRARY_REVISION));
        assert!(upgrade_kinds(upgraded.clone()).is_empty(), "a second run should do nothing");

        // Deleting the new shelves afterwards is a decision, and sticks.
        let without: Vec<Kind> =
            upgraded.into_iter().filter(|k| !added.contains(&k.slug.as_str())).collect();
        assert!(upgrade_kinds(without).is_empty());
    }

    #[test]
    fn a_library_at_revision_one_gains_drinks_and_recipes_to_cook_from() {
        let upgraded = upgrade_kinds(revision_one());
        assert_eq!(upgraded.len(), revision_one().len() + 2, "two shelves added, none lost");

        let drinks = by_slug(&upgraded, "drink");
        assert_eq!(drinks.name, "Drinks");
        assert_eq!(drinks.fields[0].key, "type");
        assert!(drinks.fields[0].suggestions.iter().any(|s| s == "Mocktail"));
        assert_eq!(drinks.revision, LIBRARY_REVISION);
        assert!(upgraded.iter().all(|k| {
            matches!(k.slug.as_str(), "drink" | AUDIOBOOK_SLUG) || k.sort_order < drinks.sort_order
        }));

        // The two short fields at the head, the old ones where they were,
        // and the two lists at the foot.
        assert_eq!(
            keys(by_slug(&upgraded, "recipe")),
            ["course", "cuisine", "source", "serves", "time", "url", "ingredients", "method"]
        );
        let recipe = by_slug(&upgraded, "recipe");
        assert_eq!(recipe.fields[6].field_type, FieldType::List);

        // Articles gain what a paper is cited by, after what they had.
        assert_eq!(
            keys(by_slug(&upgraded, ARTICLE_SLUG)),
            ["publication", "author", "url", "doi", "volume", "issue", "pages"]
        );

        // Nothing else was touched: the other shelves are as they were, but
        // stamped.
        for (before, after) in revision_one().iter().zip(&upgraded) {
            if !matches!(before.slug.as_str(), "recipe" | "article") {
                assert_eq!(before.fields, after.fields, "{} changed", before.slug);
                assert_eq!(before.name, after.name);
            }
        }
    }

    #[test]
    fn a_recipe_shelf_somebody_already_extended_keeps_their_fields() {
        let mut kinds = revision_one();
        for kind in &mut kinds {
            if kind.slug == "recipe" {
                kind.fields.push(FieldDef::new(
                    "ingredients",
                    "What you need",
                    FieldType::Multiline,
                ));
            }
        }
        // And their own shelf of drinks, made in the sidebar before there
        // was a built-in one.
        kinds.push(Kind::new("drinks", "Drinks", "Drink"));

        let upgraded = upgrade_kinds(kinds);
        let recipe = by_slug(&upgraded, "recipe");
        assert_eq!(keys(recipe).iter().filter(|k| **k == "ingredients").count(), 1);
        assert_eq!(recipe.field_label("ingredients"), "What you need");
        assert!(keys(recipe).contains(&"method"));
        assert!(upgraded.iter().all(|k| k.slug != "drink"), "a second Drinks shelf was added");
    }

    #[test]
    fn a_shelf_that_lost_its_stamp_does_not_rerun_the_upgrade() {
        // An older build, or a client that does not know the field, saves a
        // shelf without it. Somebody has since deleted Contacts and renamed
        // Movies back to Films. Neither may be undone on the next open.
        let mut kinds: Vec<Kind> = upgrade_kinds(revision_zero())
            .into_iter()
            .filter(|k| k.slug != "contact" && k.slug != "drink")
            .collect();
        for kind in &mut kinds {
            if kind.slug == "film" {
                (kind.name, kind.singular) = ("Films".into(), "Film".into());
                kind.revision = 0;
            }
        }
        // And a shelf made by hand since, which is never stamped.
        kinds.push(Kind::new("wine", "Wines", "Wine"));
        assert_eq!(kinds.last().unwrap().revision, 0);
        assert!(upgrade_kinds(kinds).is_empty());
    }

    #[test]
    fn an_upgrade_leaves_what_somebody_changed_alone() {
        let mut kinds = revision_zero();
        for kind in &mut kinds {
            match kind.slug.as_str() {
                "film" => kind.name = "Cinema".into(),
                "place" => kind.fields.insert(0, FieldDef::new("type", "Sort", FieldType::Text)),
                _ => {}
            }
        }
        // Somebody's own shelf of people, made before there was a built-in one.
        kinds.push(Kind::new("contact", "Friends", "Friend"));

        let upgraded = upgrade_kinds(kinds);
        assert_eq!(by_slug(&upgraded, "film").name, "Cinema");
        assert_eq!(by_slug(&upgraded, "series").name, "TV Shows");
        let place = by_slug(&upgraded, "place");
        assert_eq!(place.fields.iter().filter(|f| f.key == "type").count(), 1);
        assert_eq!(place.field_label("type"), "Sort");
        assert_eq!(upgraded.iter().filter(|k| k.slug == "contact").count(), 1);
        assert_eq!(by_slug(&upgraded, "contact").name, "Friends");
    }

    #[test]
    fn audiobooks_are_a_shelf_of_a_new_library_and_added_once_to_an_old_one() {
        let kinds = default_kinds();
        let shelf = by_slug(&kinds, AUDIOBOOK_SLUG);
        assert_eq!((shelf.name.as_str(), shelf.singular.as_str()), ("Audiobooks", "Audiobook"));
        assert_eq!(shelf.verbs.done, "Heard");
        assert_eq!(shelf.progress_unit, "minute");
        assert_eq!(keys(shelf), ["author", "narrator"]);

        let mut old: Vec<Kind> = kinds.into_iter().filter(|k| k.slug != AUDIOBOOK_SLUG).collect();
        for kind in &mut old {
            kind.revision = 4;
        }
        let upgraded = upgrade_kinds(old.clone());
        assert_eq!(upgraded.len(), old.len() + 1);
        let added = by_slug(&upgraded, AUDIOBOOK_SLUG);
        assert!(added.builtin);
        assert!(
            upgraded.iter().all(|k| k.slug == AUDIOBOOK_SLUG || k.sort_order < added.sort_order)
        );
        assert!(upgraded.iter().all(|k| k.revision == LIBRARY_REVISION));
        // Deleted afterwards, it stays deleted.
        let without: Vec<Kind> =
            upgraded.into_iter().filter(|k| k.slug != AUDIOBOOK_SLUG).collect();
        assert!(upgrade_kinds(without).is_empty());

        // A shelf somebody made by hand is the shelf.
        let mut mine = old;
        mine.push(Kind::new("listening", "Audiobooks", "Audiobook"));
        let upgraded = upgrade_kinds(mine);
        assert!(upgraded.iter().all(|k| k.slug != AUDIOBOOK_SLUG));
    }

    fn facts(kind: ContentKind) -> MediaFacts {
        MediaFacts { kind, ..Default::default() }
    }

    #[test]
    fn a_recording_goes_on_the_shelf_of_what_it_is() {
        let kinds = default_kinds();
        let slug = |k| shelf_for_media(&kinds, &facts(k)).map(|k| k.slug.as_str());
        assert_eq!(slug(ContentKind::Audiobook), Some("audiobook"));
        assert_eq!(slug(ContentKind::Podcast), Some("podcast"));
        assert_eq!(slug(ContentKind::Music), Some("music"));
        assert_eq!(slug(ContentKind::Video), Some("film"));
        assert_eq!(slug(ContentKind::Recording), Some("podcast"));

        // No Audiobooks shelf: a book read aloud is a podcast to hear, not
        // an error; with nothing of the kind at all, the first shelf showing.
        let no_audio: Vec<Kind> =
            kinds.iter().filter(|k| k.slug != AUDIOBOOK_SLUG).cloned().collect();
        assert_eq!(
            shelf_for_media(&no_audio, &facts(ContentKind::Audiobook)).unwrap().slug,
            "podcast"
        );
        let only = vec![Kind::new("games", "Games", "Game")];
        assert_eq!(shelf_for_media(&only, &facts(ContentKind::Music)).unwrap().slug, "games");
        assert!(shelf_for_media(&[], &facts(ContentKind::Music)).is_none());
    }

    #[test]
    fn an_audiobook_part_is_titled_by_its_book_and_made_from_its_tags() {
        let kinds = default_kinds();
        let shelf = by_slug(&kinds, AUDIOBOOK_SLUG);
        let file = FileId::new();
        let about = DocMeta {
            title: "Chapter 3".into(),
            authors: vec!["Charles Dickens".into(), " ".into()],
            published: "2019-05-01".into(),
            description: "<b>A Christmas Carol</b>, read by Tim Curry".into(),
            ..Default::default()
        };
        let tagged = MediaFacts {
            kind: ContentKind::Audiobook,
            album: "A Christmas Carol".into(),
            ..Default::default()
        };
        let item = item_from_media(shelf, file, "03 - Chapter 3.m4b", &about, &tagged);
        assert_eq!(item.title, "A Christmas Carol");
        assert_eq!(item.creator, "Charles Dickens");
        assert_eq!(item.year, Some(2019));
        assert!(!item.summary.contains('<'), "{}", item.summary);
        assert_eq!(item.files, vec![file]);
        assert_eq!(item.source, FILE_SOURCE);
        assert_eq!(item.facts.get("author").map(String::as_str), Some("Charles Dickens"));
        assert!(!item.facts.contains_key("artist"), "the shelf has no such field");

        // Untagged album: the file's own title; and with none, its name.
        let plain = MediaFacts { kind: ContentKind::Audiobook, ..Default::default() };
        assert_eq!(item_from_media(shelf, file, "x.m4b", &about, &plain).title, "Chapter 3");
        let bare = DocMeta::default();
        assert_eq!(item_from_media(shelf, file, "Dune.m4b", &bare, &plain).title, "Dune");
        assert_eq!(item_from_media(shelf, file, "", &bare, &plain).title, "Untitled recording");

        // A podcast episode keeps its own title even when it has an album.
        let episode = MediaFacts {
            kind: ContentKind::Podcast,
            album: "The Show".into(),
            ..Default::default()
        };
        assert_eq!(item_from_media(shelf, file, "e.mp3", &about, &episode).title, "Chapter 3");
    }

    #[test]
    fn an_empty_library_is_left_to_the_seeding() {
        assert!(upgrade_kinds(Vec::new()).is_empty());
    }

    #[test]
    fn a_kind_speaks_its_own_language() {
        let books = default_kinds().into_iter().find(|k| k.slug == "book").unwrap();
        assert_eq!(books.verbs.for_status(ItemStatus::Active), "Reading");
        assert_eq!(books.verbs.for_status(ItemStatus::Done), "Read");
        let games = default_kinds().into_iter().find(|k| k.slug == "game").unwrap();
        assert_eq!(games.verbs.for_status(ItemStatus::Active), "Playing");
    }

    #[test]
    fn a_fact_outlives_the_field_that_named_it() {
        // The bug this guards: deleting a field from a kind silently
        // deleting the value off every item, so putting the field back
        // brings nothing with it.
        let mut books = Kind::new("book", "Books", "Book").with_fields(vec![FieldDef::new(
            "isbn",
            "ISBN",
            FieldType::Text,
        )]);
        assert_eq!(books.field_label("isbn"), "ISBN");
        books.fields.clear();
        assert_eq!(books.field_label("isbn"), "isbn", "an orphaned fact still has a label");
    }

    #[test]
    fn progress_is_a_fraction_only_when_there_is_an_end_in_sight() {
        let half = Progress::new(200, Some(400), "page");
        assert_eq!(half.fraction(), Some(0.5));
        // A series airing weekly has no total, and inventing one would be
        // worse than drawing no bar.
        assert_eq!(Progress::new(6, None, "episode").fraction(), None);
        // Nor does a total of zero divide.
        assert_eq!(Progress::new(1, Some(0), "page").fraction(), None);
        // Past the end reads as done, not as 130%.
        assert_eq!(Progress::new(520, Some(400), "page").fraction(), Some(1.0));
    }

    #[test]
    fn stars_round_trip_through_the_stored_scale() {
        for tenth in 0..=10 {
            let want = tenth as f32 / 2.0;
            assert_eq!(stars(from_stars(want)), want, "{want} stars did not survive");
        }
        assert_eq!(stars(100), 5.0);
        assert_eq!(stars(0), 0.0);
        // Somebody else's 82% lands on the nearest half we can draw.
        assert_eq!(stars(82), 4.0);
        assert_eq!(stars(85), 4.5);
    }

    #[test]
    fn foreign_scales_normalise_onto_one_hundred() {
        assert_eq!(normalize_rating(4.0, 5.0), Some(80));
        assert_eq!(normalize_rating(9.4, 10.0), Some(94));
        assert_eq!(normalize_rating(82.0, 100.0), Some(82));
        // A source we misread gives no rating rather than a nonsense one.
        assert_eq!(normalize_rating(4.0, 0.0), None);
        assert_eq!(normalize_rating(f64::NAN, 5.0), None);
        assert_eq!(normalize_rating(-1.0, 5.0), None);
        // And one that overshoots its own scale is clamped, not believed.
        assert_eq!(normalize_rating(11.0, 10.0), Some(100));
    }

    #[test]
    fn finishing_something_dates_it_without_overwriting_what_you_said() {
        let kind = KindId::new();
        let mut item = Item::new(kind, "Dune");
        item.set_status(ItemStatus::Active, date(2026, 3, 3));
        assert_eq!(item.started_on, Some(date(2026, 3, 3)));

        // Tidying the shelf a month later must not rewrite the start.
        item.set_status(ItemStatus::Done, date(2026, 4, 2));
        assert_eq!(item.started_on, Some(date(2026, 3, 3)), "the start was overwritten");
        assert_eq!(item.finished_on, Some(date(2026, 4, 2)));

        // ...but putting it back on the wishlist means it was never started.
        item.set_status(ItemStatus::Wishlist, date(2026, 4, 3));
        assert_eq!(item.started_on, None);
        assert_eq!(item.finished_on, None);
    }

    #[test]
    fn a_byline_degrades_gracefully() {
        let kind = KindId::new();
        let mut item = Item::new(kind, "Dune");
        assert_eq!(item.byline(), "");
        item.year = Some(1965);
        assert_eq!(item.byline(), "1965");
        item.creator = "Frank Herbert".into();
        assert_eq!(item.byline(), "Frank Herbert \u{00b7} 1965");
        item.year = None;
        assert_eq!(item.byline(), "Frank Herbert");
    }

    #[test]
    fn searchable_text_reaches_the_kind_specific_facts() {
        // "the Thai place on Mill Road" is a question about an address.
        let mut item = Item::new(KindId::new(), "Som Saa");
        item.facts.insert("address".into(), "14 Mill Road, Cambridge".into());
        item.tags = vec!["dinner".into()];
        let text = item.searchable_text().to_lowercase();
        assert!(text.contains("mill road"));
        assert!(text.contains("dinner"));
    }

    #[test]
    fn wire_names_match_the_serde_representation() {
        for s in ItemStatus::ALL {
            assert_eq!(serde_json::to_string(&s).unwrap(), format!("\"{}\"", s.as_str()));
        }
        for e in LogEvent::ALL {
            assert_eq!(serde_json::to_string(&e).unwrap(), format!("\"{}\"", e.as_str()));
        }
        for f in FieldType::ALL {
            assert_eq!(serde_json::to_string(&f).unwrap(), format!("\"{}\"", f.as_str()));
            assert_eq!(FieldType::parse(f.as_str()), Some(f));
        }
    }

    #[test]
    fn a_field_type_from_a_newer_build_reads_as_text() {
        // The shelf has to open. A field drawn as a plain line is a shelf
        // that is slightly less pretty; one that fails to deserialize takes
        // every item on it off the screen.
        let field: FieldDef =
            serde_json::from_str(r#"{"key":"k","label":"K","fieldType":"hologram"}"#).unwrap();
        assert_eq!(field.field_type, FieldType::Text);
    }

    #[test]
    fn only_the_two_completion_events_count_as_a_time_through() {
        assert!(LogEvent::Finished.is_completion());
        assert!(LogEvent::Revisited.is_completion());
        for e in [LogEvent::Started, LogEvent::Progress, LogEvent::Note, LogEvent::Stopped] {
            assert!(!e.is_completion(), "{e:?} should not count as a time through");
        }
    }

    #[test]
    fn an_item_survives_a_json_round_trip_with_every_field_set() {
        let kind = KindId::new();
        let mut item = Item::new(kind, "Dune");
        item.subtitle = "Book one".into();
        item.creator = "Frank Herbert".into();
        item.year = Some(1965);
        item.status = ItemStatus::Done;
        item.rating = Some(90);
        item.external = vec![ExternalRating {
            source: "Open Library".into(),
            score: 84,
            count: Some(1204),
            url: "https://openlibrary.org/works/OL893415W".into(),
        }];
        item.cover = Some(BlobId::of(b"a cover"));
        item.cover_url = "https://covers.openlibrary.org/b/id/1.jpg".into();
        item.summary = "A desert planet.".into();
        item.notes = "Better than I remembered.".into();
        item.tags = vec!["sci-fi".into()];
        item.facts.insert("isbn".into(), "9780441013593".into());
        item.links = vec![Link { label: "Open Library".into(), url: "https://ol.org".into() }];
        item.progress = Some(Progress::new(412, Some(412), "page"));
        item.favourite = true;
        item.started_on = Some(date(2026, 3, 3));
        item.finished_on = Some(date(2026, 4, 2));
        item.source = "openLibrary".into();

        let round: Item = serde_json::from_slice(&serde_json::to_vec(&item).unwrap()).unwrap();
        assert_eq!(round, item);
    }

    #[test]
    fn an_item_nothing_was_found_for_still_sends_every_list() {
        // The interface reads these without checking they are there. An item
        // typed in by hand -- or one the lookup came back empty for -- is
        // exactly the one where they are empty, and leaving them out of the
        // JSON is what made such a card throw instead of drawing.
        let item = Item::new(KindId::new(), "A film nobody has heard of");
        let json = serde_json::to_value(&item).unwrap();
        assert_eq!(json["external"], serde_json::json!([]));
        assert_eq!(json["links"], serde_json::json!([]));
        assert_eq!(json["facts"], serde_json::json!({}));
        assert_eq!(json["tags"], serde_json::json!([]));

        let result = crate::websearch::SearchResult::default();
        assert_eq!(serde_json::to_value(&result).unwrap()["facts"], serde_json::json!({}));
    }

    #[test]
    fn a_kind_survives_a_json_round_trip() {
        for kind in default_kinds() {
            let round: Kind = serde_json::from_slice(&serde_json::to_vec(&kind).unwrap()).unwrap();
            assert_eq!(round, kind);
        }
    }

    #[test]
    fn an_items_serialised_form_is_stable_across_saves() {
        // Facts are a BTreeMap so that two saves of an unchanged item make
        // identical bytes. With a HashMap this passes about one run in a
        // thousand, which is the worst way for it to fail.
        let mut item = Item::new(KindId::new(), "Som Saa");
        for (k, v) in [("cuisine", "Thai"), ("phone", "01223"), ("address", "Mill Road")] {
            item.facts.insert(k.into(), v.into());
        }
        let once = serde_json::to_vec(&item).unwrap();
        for _ in 0..16 {
            assert_eq!(serde_json::to_vec(&item).unwrap(), once);
        }
    }

    // ---- Items from files ------------------------------------------------

    fn meta(title: &str, authors: &[&str], identifiers: &[&str]) -> DocMeta {
        DocMeta {
            title: title.into(),
            authors: authors.iter().map(|a| a.to_string()).collect(),
            identifiers: identifiers.iter().map(|i| i.to_string()).collect(),
            ..Default::default()
        }
    }

    fn shelf_slug(kinds: &[Kind], format: DocFormat, meta: &DocMeta) -> Option<String> {
        shelf_for_document(kinds, format, meta).map(|k| k.slug.clone())
    }

    #[test]
    fn an_epub_goes_on_books_and_a_pdf_with_a_doi_on_articles() {
        let kinds = default_kinds();
        let plain = meta("", &[], &[]);
        let with_doi = meta("", &[], &["doi:10.1038/nature14539"]);
        assert_eq!(shelf_slug(&kinds, DocFormat::Epub, &plain).as_deref(), Some("book"));
        // A book with a DOI is still a book.
        assert_eq!(shelf_slug(&kinds, DocFormat::Epub, &with_doi).as_deref(), Some("book"));
        assert_eq!(shelf_slug(&kinds, DocFormat::Pdf, &with_doi).as_deref(), Some("article"));
        assert_eq!(shelf_slug(&kinds, DocFormat::Pdf, &plain).as_deref(), Some("book"));
        assert_eq!(shelf_slug(&kinds, DocFormat::Markdown, &plain).as_deref(), Some("book"));
        // An ISBN is not a DOI, and neither is a DOI-shaped scrap of text.
        let isbn = meta("", &[], &["isbn:9780141439518", "doi:not a doi"]);
        assert_eq!(shelf_slug(&kinds, DocFormat::Pdf, &isbn).as_deref(), Some("book"));
    }

    #[test]
    fn a_shelf_is_found_by_what_it_is_called_underneath_or_by_hand() {
        let mut kinds =
            vec![Kind::new("films", "Films", "Film"), Kind::new("misc", "Papers", "Paper")];
        kinds.push(Kind::new("custom", "Books", "Book"));
        // Made by hand before there was a built-in one: its name says it.
        assert_eq!(
            shelf_slug(&kinds, DocFormat::Epub, &meta("", &[], &[])).as_deref(),
            Some("custom")
        );
        // No Books at all: the first shelf that is showing, not a refusal;
        // and a hidden one is passed over.
        let mut kinds =
            vec![Kind::new("films", "Films", "Film"), Kind::new("music", "Music", "Album")];
        kinds[0].visible = false;
        assert_eq!(
            shelf_slug(&kinds, DocFormat::Epub, &meta("", &[], &[])).as_deref(),
            Some("music")
        );
        kinds[1].visible = false;
        assert_eq!(
            shelf_slug(&kinds, DocFormat::Epub, &meta("", &[], &[])).as_deref(),
            Some("films")
        );
        assert!(shelf_for_document(&[], DocFormat::Epub, &meta("", &[], &[])).is_none());
        // A PDF with a DOI and no Articles shelf takes Books.
        let kinds: Vec<Kind> =
            default_kinds().into_iter().filter(|k| k.slug != "article").collect();
        let paper = meta("", &[], &["doi:10.1038/nature14539"]);
        assert_eq!(shelf_slug(&kinds, DocFormat::Pdf, &paper).as_deref(), Some("book"));
    }

    #[test]
    fn a_book_is_made_from_what_its_file_says_about_itself() {
        let kinds = default_kinds();
        let books = by_slug(&kinds, "book");
        let file = FileId::new();
        let mut about = meta(
            "Pride and Prejudice",
            &["Jane Austen", "  "],
            &["isbn:978-0-14-143951-8", "uuid:1234"],
        );
        about.published = "1813-01-28T00:00:00Z".into();
        about.publisher = "Penguin &amp; Co".into();
        about.description = "<p>A <em>novel</em> of manners.</p>\n<p>Hertfordshire.</p>".into();
        about.subjects = vec!["Fiction".into()];

        let item = item_from_document(books, file, "pride-and-prejudice.epub", &about);
        assert_eq!(item.kind_id, books.id);
        assert_eq!(item.title, "Pride and Prejudice");
        assert_eq!(item.creator, "Jane Austen");
        assert_eq!(item.year, Some(1813));
        assert_eq!(item.summary, "A novel of manners. Hertfordshire.");
        assert_eq!(item.status, ItemStatus::Wishlist);
        assert_eq!(item.progress, None);
        assert_eq!(item.files, vec![file], "the file is the reading copy");
        assert_eq!(item.source, FILE_SOURCE);
        let fact = |key: &str| item.facts.get(key).map(String::as_str);
        assert_eq!(fact("author"), Some("Jane Austen"));
        assert_eq!(fact("isbn"), Some("9780141439518"), "hyphens are not part of it");
        assert_eq!(fact("publisher"), Some("Penguin & Co"));
        assert_eq!(fact("doi"), None, "Books has no DOI field to put one in");
    }

    #[test]
    fn a_paper_is_made_with_its_doi_and_only_on_a_shelf_that_has_a_place_for_it() {
        let kinds = default_kinds();
        let articles = by_slug(&kinds, ARTICLE_SLUG);
        let about = meta(
            "Deep learning",
            &["Yann LeCun", "Yoshua Bengio", "Geoffrey Hinton"],
            &["doi:https://doi.org/10.1038/nature14539"],
        );
        let item = item_from_document(articles, FileId::new(), "nature14539.pdf", &about);
        assert_eq!(item.creator, "Yann LeCun, Yoshua Bengio, Geoffrey Hinton");
        assert_eq!(item.facts.get("doi").map(String::as_str), Some("10.1038/nature14539"));
        assert_eq!(doi_in(&about).as_deref(), Some("10.1038/nature14539"));

        // On Books, the same file keeps the author and drops the DOI.
        let item = item_from_document(by_slug(&kinds, "book"), FileId::new(), "x.pdf", &about);
        assert!(item.facts.contains_key("author") && !item.facts.contains_key("doi"));
    }

    #[test]
    fn a_file_with_no_title_of_its_own_is_called_by_its_name() {
        let kinds = default_kinds();
        let books = by_slug(&kinds, "book");
        for (title, name, want) in [
            ("", "Moby Dick.epub", "Moby Dick"),
            ("   ", "notes.v2.md", "notes.v2"),
            ("Microsoft Word - Document1.docx", "thesis.pdf", "thesis"),
            ("untitled", "scan0042.pdf", "scan0042"),
            ("report.doc", "q3.pdf", "q3"),
            // No extension, or something that is not one.
            ("", "README", "README"),
            ("", "a file with a dot. and then words", "a file with a dot. and then words"),
            // A real title is kept whatever the file is called.
            ("Moby-Dick; or, The Whale", "scan0042.pdf", "Moby-Dick; or, The Whale"),
        ] {
            let item = item_from_document(books, FileId::new(), name, &meta(title, &[], &[]));
            assert_eq!(item.title, want, "{title:?} in {name:?}");
        }
        // A hidden file is all extension, and an item still has to have a title.
        let item = item_from_document(books, FileId::new(), ".md", &meta("", &[], &[]));
        assert_eq!(item.title, ".md");
        let item = item_from_document(books, FileId::new(), "", &meta("", &[], &[]));
        assert_eq!(item.title, "Untitled document");
    }

    #[test]
    fn what_a_file_says_about_itself_is_cut_to_what_a_card_holds() {
        let kinds = default_kinds();
        let books = by_slug(&kinds, "book");
        let mut about = meta(&"T".repeat(1000), &[], &[]);
        about.description = "word ".repeat(400);
        let item = item_from_document(books, FileId::new(), "x.epub", &about);
        assert_eq!(item.title.chars().count(), MAX_FILE_TITLE_CHARS);
        assert!(item.summary.chars().count() <= 481);
        assert!(item.summary.ends_with('\u{2026}'));
        let many: Vec<&str> = vec!["A", "B", "C", "D", "E", "F", "G"];
        let item = item_from_document(books, FileId::new(), "x.epub", &meta("T", &many, &[]));
        assert_eq!(item.creator, "A, B, C, D, E et al.");
    }

    #[test]
    fn a_new_item_names_its_file_in_its_json_and_an_old_one_has_none() {
        let mut item = Item::new(KindId::new(), "Dune");
        assert_eq!(serde_json::to_value(&item).unwrap()["files"], serde_json::json!([]));
        let file = FileId::new();
        item.files = vec![file];
        let round: Item = serde_json::from_slice(&serde_json::to_vec(&item).unwrap()).unwrap();
        assert_eq!(round.files, vec![file]);
        // An item written before there were files has no such key.
        let mut json = serde_json::to_value(Item::new(KindId::new(), "Dune")).unwrap();
        json.as_object_mut().unwrap().remove("files");
        let old: Item = serde_json::from_value(json).unwrap();
        assert!(old.files.is_empty());
    }
}
