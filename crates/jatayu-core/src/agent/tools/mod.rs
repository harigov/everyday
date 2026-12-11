//! What the assistant can actually do, and the arguments it must get right.
//!
//! This is the whole of the agent's capability, and it is here — in the core,
//! synchronous, with no model provider and no socket anywhere — for the same
//! reason [`ics`](crate::ics) and [`websearch`](crate::websearch) are. The
//! shell above wraps each of these in whatever shape its harness wants and
//! opens the connection; every question about what a tool *does* is answered
//! and tested in this file, offline, in microseconds.
//!
//! # Naming, and why it is not the command surface
//!
//! There are 80-odd Tauri commands and 30-odd tools, and the mapping is
//! deliberately not one to one. A command exists to serve one control in the
//! interface; a tool exists to be *chosen correctly by a model reading a
//! list of names*. So the four ways the interface has of saving an item are
//! one `update_item` here, `save_tasks` (a bulk reorder the board needs) has
//! no tool at all, and the names are verbs in the domain's own words rather
//! than in the storage layer's.
//!
//! # Effects, and what the confirmation gate is for
//!
//! Every tool declares an [`Effect`]. [`Effect::Destructive`] is not "writes
//! something" — creating a task writes something — it is "removes something
//! that cannot be reconstructed from what remains". This application has no
//! undo stack, so a delete the model chose on a misreading is gone, and
//! [`AgentSettings::confirm_destructive`](crate::agent::AgentSettings::confirm_destructive)
//! is what stands between a plausible misreading and a lost project. The
//! flag is data rather than a naming convention precisely so the gate cannot
//! be defeated by someone adding a tool and forgetting the prefix.
//!
//! # Ids, and why every tool takes one
//!
//! A model cannot invent a UUIDv7 and must not be encouraged to try: every
//! mutating tool takes an id, and the tool that finds ids is a different
//! call. The cost is a round trip before every edit. The benefit is that
//! "update the deck task" cannot silently become an update to whichever task
//! the model's first guess happened to name.
//!
//! # Layout
//!
//! Declaring a tool is a few lines; the run function and the JSON
//! projections behind it are a few hundred, so each domain has its own file
//! — `journals`, `notes`, `tasks`, `time`, `library`, `trackers`, `purpose`,
//! `routines`, `proposals`, `memory`, `conversations`, `skills`, `mail`,
//! `meetings` — ending in a `TOOLS` slice this module
//! concatenates in catalogue order. Orientation (`overview`, `search`)
//! travels with `journals`, since both use [`Domain::Journals`] and neither
//! is big enough to want a file of its own.
//!
//! # Which of them a turn is offered
//!
//! Not all of them: every step of a turn reads the schema of every tool it is
//! offered, and tool choice degrades long before the whole catalogue. The
//! `kits` module says which tools are the **core**, offered every turn, and
//! which belong to a **kit** that joins a conversation when it needs it --
//! [`Tool::kit`], [`KitSet`], and the words and screens that point at a kit.
//! A tool's domain still decides whether it exists in this vault at all
//! ([`available`]); its kit decides whether *this turn* is told of it.

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::OnceLock;

use crate::error::{Error, Result};
use crate::id::{AreaId, ConversationId, GoalId};
use crate::purpose::Purpose;
use crate::record::RecordKind;
use crate::vault::Vault;
use crate::zone::zone_of;
use jiff::civil::Date;

/// Declare one entry in a domain's `TOOLS` slice.
///
/// The six-argument form is every tool that destroys nothing and cannot be
/// proposed while dreaming, or that has nothing worth saying about what it
/// would destroy; the seven-argument form adds a `describe` function for a
/// destructive tool the confirmation gate needs to name a subject for; the
/// eight-argument form adds a `build` function on top, for a tool that
/// [`dispatch`] may turn into a [`crate::proposal::Proposal`] instead of
/// running -- see [`Built`]. A tool with a `build` but nothing to `describe`
/// passes `None` explicitly in the seventh position rather than gaining a
/// ninth arity, since arity alone cannot tell "no describe" from "no build"
/// apart once both are optional. Splitting on arity rather than always
/// asking for every argument keeps the common case -- most tools have
/// neither -- free of the `None, None` nobody reads.
///
/// Defined before the domain modules below so that each of them can call it
/// by name: a `macro_rules!` macro is only visible to code that comes after
/// it textually, including a `mod` declared afterwards.
macro_rules! tool {
    ($name:literal, $effect:ident, $domain:ident, $schema:expr, $desc:literal, $run:expr) => {
        tool!($name, $effect, $domain, $schema, $desc, $run, None, None)
    };
    ($name:literal, $effect:ident, $domain:ident, $schema:expr, $desc:literal, $run:expr, $describe:expr) => {
        tool!($name, $effect, $domain, $schema, $desc, $run, $describe, None)
    };
    ($name:literal, $effect:ident, $domain:ident, $schema:expr, $desc:literal, $run:expr, $describe:expr, $build:expr) => {
        Tool {
            name: $name,
            description: $desc,
            // Fully qualified rather than `Effect::$effect`: a path whose
            // last segment is a metavariable captured from the call site
            // resolves its leading segment at the call site too, which is
            // fine when the macro is used in this file and breaks the
            // moment a domain module -- which does not import `Effect` or
            // `Domain`, and should not have to -- calls it instead.
            effect: crate::agent::tools::Effect::$effect,
            domain: crate::agent::tools::Domain::$domain,
            schema: || $schema,
            run: $run,
            describe: $describe,
            build: $build,
            outward_when: None,
            direct_when: None,
            destructive_when: None,
            // Set by each tool with struct-update syntax:
            // `Tool { keeps: Some(Keeps::No), ..tool!(..) }`. Left `None`, a
            // write or a read fails the catalogue's own tests.
            keeps: None,
            hears: None,
            recoverable: crate::agent::tools::Recoverable::No,
            draws_from: &[],
        }
    };
}

mod calendar;
mod conversations;
mod drive;
mod growth;
mod proactive;
// `pub(crate)` for one reader outside the catalogue: `agent::onscreen`, which
// describes the document open in the reader under the same gate these tools
// answer to.
pub(crate) mod documents;
mod health;
mod jobs;
mod journals;
// Which tools a turn is offered: the core, and the kits that join it.
mod kits;
mod library;
// Up Next's memory and the player's moment: `recall`, `what_was_said`.
mod listening;
// `pub(crate)` for one reader outside the catalogue: `agent::onscreen`, which
// describes an open thread only when `mail::permits` says the tools could
// have read it.
mod files;
pub(crate) mod mail;
mod meetings;
mod memory;
mod money;
mod news;
mod notes;
mod proposals;
mod purpose;
mod routines;
mod screentime;
mod skills;
mod tasks;
mod time;
mod trackers;
mod trash;

pub use journals::{READ_OWN_JOURNAL, WRITE_OWN_JOURNAL};
pub use kits::{
    CORE_BUDGET_CHARS, Kit, KitSet, LOAD_TOOLS, from_screen as kits_from_screen,
    from_words as kits_from_words, index as kit_index, kit_of,
};
pub use mail::readable_thread;

/// What running a tool does to the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Effect {
    /// Changes nothing. Always safe to run, never confirmed, and the
    /// majority of the catalogue — an agent that is any good spends most of
    /// its turns reading.
    Read,
    /// Creates or edits a record. Applied without asking, because it is
    /// recoverable by hand: a wrongly-created task can be deleted and a
    /// wrongly-edited one edited back.
    Write,
    /// Removes something. Gated on
    /// [`AgentSettings::confirm_destructive`](crate::agent::AgentSettings::confirm_destructive),
    /// because there is no undo in this application and no way back.
    Destructive,
    /// Reaches somebody who is not the vault's owner. `send_draft` and
    /// `respond_to_invite` carry this effect: sending removes nothing -- a
    /// [`Destructive`](Effect::Destructive) call and this one are answering
    /// different questions -- but neither can be taken back either, and both
    /// put words in front of a stranger rather than only changing a
    /// record. So it is confirmed in chat unconditionally, independent of
    /// [`AgentSettings::confirm_destructive`](crate::agent::AgentSettings::confirm_destructive)
    /// -- there is no setting that sends without asking -- and an
    /// unattended routine run refuses it outright rather than asking a
    /// question nobody is there to answer, the same way `create_routine`
    /// already refuses to make more of itself. See
    /// `agent::tools::mail`'s module docs for the whole of the reasoning.
    Outward,
}

impl Effect {
    pub fn is_write(self) -> bool {
        !matches!(self, Effect::Read)
    }
}

/// Which optional storage domain a tool needs.
///
/// Checked before the model is ever told a tool exists, so a vault on the
/// Markdown backend offers an assistant that can read and write entries and
/// is not offered — and cannot hallucinate having — a task list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Domain {
    Journals,
    Notes,
    Tasks,
    Calendars,
    Library,
    Trackers,
    Purpose,
    /// The assistant's own standing work.
    Routines,
    /// Work it takes on in the background -- see `agent::tools::jobs`.
    Jobs,
    Agent,
    /// Mailboxes, threads, drafts and the outbox -- see `agent::tools::mail`.
    ///
    /// Availability here only asks what every other domain asks: does the
    /// backend store this at all. *Which* mail tools a given caller actually
    /// sees is a second, caller-shaped question -- whether any account
    /// permits them -- that [`available`] does not ask and [`available_for`]
    /// does; see that function and `agent::tools::mail::offered_to`.
    Mail,
    /// Meeting notes: the recording history and the transcripts kept beside
    /// them -- see `agent::tools::meetings`. Read-only: nothing here starts
    /// a recording or names a speaker, both of which need the pipeline
    /// `jatayu_service::meeting` owns.
    Meetings,
    /// The Feed: what somebody follows, and the stories it brings -- see
    /// `agent::tools::news`.
    News,
    /// Money: accounts, transactions, categories and budgets -- see
    /// `agent::tools::money`. Never a credential: no tool here reads the
    /// Plaid keys or a link's token, and none could.
    Money,
    /// Screen time: how long went on which apps and sites -- see
    /// `agent::tools::screentime`. Read-only, and never a window title.
    ScreenTime,
    /// Files: finding, reading and organising what is in the files folder
    /// and the sealed files -- see `agent::tools::files`. Gated by
    /// [`crate::files::FilesSettings::assistant_access`].
    Files,
    /// Health: what a watch measured, medications and doses, conditions,
    /// labs, documents and meals -- see `agent::tools::health`. Never a
    /// dose change or a diagnosis.
    Health,
}

/// The domains private enough that an MCP client reaches them only through a
/// token that names each one, a background job never reaches them at all, and
/// a tool of another domain that could hand one of their records over leaves
/// it out for a caller that may not see it ([`ToolContext::withheld`]).
///
/// One list, read by `jatayu-server`'s `mcp.rs`, `jatayu-service`'s
/// `domains::meta` and its agent's job tools, so that a fifth such domain is
/// added once and kept from every one of them alike.
pub const PRIVATE_DOMAINS: &[Domain] =
    &[Domain::Money, Domain::ScreenTime, Domain::Files, Domain::Health];

impl Domain {
    /// What a person calls this domain, for a sentence that says it was kept
    /// from them.
    pub fn label(self) -> &'static str {
        match self {
            Domain::Journals => "Journals",
            Domain::Notes => "Notes",
            Domain::Tasks => "Tasks",
            Domain::Calendars => "Calendars",
            Domain::Library => "Library",
            Domain::Trackers => "Trackers",
            Domain::Purpose => "Purpose",
            Domain::Routines => "Routines",
            Domain::Jobs => "Jobs",
            Domain::Agent => "Assistant",
            Domain::Mail => "Mail",
            Domain::Meetings => "Meetings",
            Domain::News => "Feed",
            Domain::Money => "Money",
            Domain::ScreenTime => "Screen time",
            Domain::Files => "Files",
            Domain::Health => "Health",
        }
    }

    /// Every domain there is, in no particular order. Exists so a test that
    /// means "every domain" can say so, rather than enumerating them by hand
    /// and silently going stale the day one is added.
    pub const ALL: [Domain; 17] = [
        Domain::Journals,
        Domain::Notes,
        Domain::Tasks,
        Domain::Calendars,
        Domain::Library,
        Domain::Trackers,
        Domain::Purpose,
        Domain::Routines,
        Domain::Jobs,
        Domain::Agent,
        Domain::Mail,
        Domain::Meetings,
        Domain::News,
        Domain::Money,
        Domain::ScreenTime,
        Domain::Files,
        Domain::Health,
    ];

    /// The app whose switch takes this domain's tools away from the assistant
    /// -- an interface section id, as [`SetupProgress::apps_off`] keeps them --
    /// or `None` for a domain whose tools stay whatever is switched off.
    ///
    /// A person who switches an app off has said they do not use it, so the
    /// assistant is not told its tools exist either: it would otherwise offer
    /// to file a task in an app they never see, or answer from a mailbox they
    /// put away. What stays is what the assistant itself stands on: the
    /// journal, which cannot be switched off; the library, whose people,
    /// books, recipes and places it draws on whatever it is asked; habits,
    /// areas and goals, which the journal and Home show as well; and its own
    /// routines, jobs, memories and proposals.
    ///
    /// [`SetupProgress::apps_off`]: crate::setup::SetupProgress::apps_off
    pub fn app(self) -> Option<&'static str> {
        match self {
            Domain::Notes | Domain::Meetings => Some("notes"),
            Domain::Tasks => Some("todo"),
            Domain::Calendars => Some("calendar"),
            Domain::Mail => Some("mail"),
            Domain::News => Some("feed"),
            Domain::Money => Some("money"),
            Domain::ScreenTime => Some("screentime"),
            Domain::Files => Some("files"),
            Domain::Health => Some("health"),
            Domain::Journals
            | Domain::Library
            | Domain::Trackers
            | Domain::Purpose
            | Domain::Routines
            | Domain::Jobs
            | Domain::Agent => None,
        }
    }

    /// Can this vault serve the domain, and may a model be shown it at all?
    /// `pub(crate)` for `agent::onscreen`, which describes a record on screen
    /// only on the terms a tool would have read it.
    pub(crate) fn available(self, vault: &Vault) -> bool {
        self.sensitivity() == Sensitivity::Ordinary
            && match self {
                Domain::Journals => true,
                Domain::Notes => vault.supports_notes(),
                Domain::Tasks => vault.supports_tasks(),
                Domain::Calendars => vault.supports_calendars(),
                Domain::Library => vault.supports_library(),
                Domain::Trackers => vault.supports_trackers(),
                Domain::Purpose => vault.supports_purpose(),
                Domain::Routines => vault.supports_routines(),
                Domain::Jobs => vault.supports_jobs(),
                Domain::Agent => vault.supports_agent(),
                Domain::Mail => vault.supports_mail() && vault.supports_accounts(),
                Domain::Meetings => vault.supports_meetings(),
                Domain::News => vault.supports_news(),
                Domain::Money => vault.supports_money(),
                Domain::ScreenTime => vault.supports_screen_time(),
                Domain::Files => vault.supports_files(),
                Domain::Health => vault.supports_health(),
            }
    }

    /// Written out rather than defaulted, so adding a domain is a decision
    /// somebody made rather than one they inherited. A `Passwords` variant
    /// added here without a line in this match will not compile.
    pub fn sensitivity(self) -> Sensitivity {
        match self {
            Domain::Journals
            // A note is writing, like an entry, and is the place the
            // assistant puts anything longer than a paragraph of its own.
            | Domain::Notes
            | Domain::Tasks
            | Domain::Calendars
            | Domain::Library
            | Domain::Trackers
            // Areas and goals are the shape of somebody's life rather than
            // its contents, and the assistant is specifically for reasoning
            // about them -- "what did I actually spend the week on" is the
            // question the Overview exists to answer.
            | Domain::Purpose
            // Its own work. A routine that made a routine is the one
            // recursion worth thinking about, and the answer is in
            // `run_create_routine`: an unattended run may not.
            | Domain::Routines
            // Its background work: a question it is still looking into, and
            // what it found. Nothing here that a turn could not read anyway.
            | Domain::Jobs
            | Domain::Agent
            // Mail is written by strangers and its tools reach strangers,
            // which is a real risk -- but it is not the risk `Secret`
            // exists for. `Secret` is about *disclosure*: a tool that
            // should never be offered at all, whatever the settings say.
            // Mail's risk is handled instead, and handled per call: the
            // per-account switch in `AgentMailAccess`, the assistant's own
            // acknowledgement gate, `Effect::Outward`'s unconditional
            // confirmation, and the refusal on an unattended run. Excluding
            // the whole domain would also remove the thing that makes those
            // gates worth having -- an assistant that can triage and draft.
            | Domain::Mail
            // A transcript is every word somebody said on a call, which
            // sounds like the argument for `Secret` -- but the assistant is
            // specifically for reasoning about what was discussed, the same
            // case `Purpose` already makes for the shape of somebody's life.
            // What a voiceprint actually protects -- that biometric data
            // never leaves the machine, and is never handed to a model at
            // all -- is a guarantee this catalogue does not carry in the
            // first place: no tool here returns one, or a `voiceprint_id`,
            // or anything an embedding could be reconstructed from.
            | Domain::Meetings
            // Stories are strangers' words, like mail, and are handed to the
            // model under `untrusted_text` for the same reason; but nothing
            // here discloses anything about the person beyond what they
            // follow, and summarising what arrived is the point.
            | Domain::News
            // What somebody earns and spends is as private as anything here,
            // but it is not the risk `Secret` exists for: the assistant is
            // specifically for "what did I spend on food" and "can I afford
            // this", and no tool returns a credential or an account number
            // (masks only). Its risk is handled the mail way: every money
            // read taints the turn, so a fetch after one asks first, and a
            // transaction's description -- often the sender's own words --
            // reaches the model as untrusted text. See `agent::tools::money`
            // and the service's `ConfirmGate`.
            | Domain::Money
            // Which apps and sites, for how long: private, but the person's
            // own and the point of asking. No tool returns a window title --
            // the one part a stranger writes (a page's or a message's) -- so
            // nothing here is untrusted text.
            | Domain::ScreenTime
            // The person's own files, but not only words they wrote: a file
            // can have come from anywhere -- a sync tool, a download, a
            // chat. Handled the mail way: reading a file's contents taints
            // the turn, and what was read reaches the model as untrusted
            // text. Finding files by name and date does not.
            | Domain::Files => Sensitivity::Ordinary,
            // Somebody's body, medicines and diagnoses: as private as
            // anything here, but the person asked for an assistant that
            // reads it ("does rice spike me", "when is my TSH due"), and
            // chose cloud models for it. Handled the money way: a health read
            // taints the turn, and what a stranger wrote -- a document's text,
            // a food database's names, a source's device names -- reaches the
            // model as untrusted text. No tool changes a dose or a plan
            // without the person. See `agent::tools::health`.
            | Domain::Health => Sensitivity::Ordinary,
        }
    }
}

/// The domain a record kind's tools live in, for the thirty kinds one
/// actually does -- a `RecordKind::Proposal` names work the assistant
/// prepared, not a domain of its own, and answers `None`. Coarser than
/// [`RecordKind`] on purpose, the same way [`Domain::sensitivity`] and
/// [`available`] already are: several kinds share one domain (`Project`,
/// `Task` and `Block` are all `Domain::Tasks`), because a tool list is
/// offered per domain, not per table.
impl TryFrom<RecordKind> for Domain {
    type Error = ();

    fn try_from(kind: RecordKind) -> Result<Domain, ()> {
        match kind {
            RecordKind::Journal | RecordKind::Entry => Ok(Domain::Journals),
            // Templates are stored beside notes, and the notes tools are
            // where the assistant reads them.
            RecordKind::Note | RecordKind::Template => Ok(Domain::Notes),
            RecordKind::Project | RecordKind::Task | RecordKind::Block => Ok(Domain::Tasks),
            RecordKind::Calendar | RecordKind::Event => Ok(Domain::Calendars),
            RecordKind::Kind | RecordKind::Item | RecordKind::Log => Ok(Domain::Library),
            RecordKind::Tracker | RecordKind::Reading => Ok(Domain::Trackers),
            RecordKind::Area | RecordKind::Goal => Ok(Domain::Purpose),
            RecordKind::Routine | RecordKind::RoutineRun => Ok(Domain::Routines),
            RecordKind::Job => Ok(Domain::Jobs),
            RecordKind::Conversation
            | RecordKind::Message
            | RecordKind::Memory
            | RecordKind::Skill
            | RecordKind::MemoryTopic
            | RecordKind::Change => Ok(Domain::Agent),
            // Accounts have no tool domain of their own -- `Domain::Mail`
            // requires both `supports_mail()` and `supports_accounts()` --
            // so an account's tools are the mail domain's.
            RecordKind::Account
            | RecordKind::Mailbox
            | RecordKind::MailMessage
            | RecordKind::Thread
            | RecordKind::Draft
            | RecordKind::Op => Ok(Domain::Mail),
            RecordKind::Recording | RecordKind::Transcript | RecordKind::Voiceprint => {
                Ok(Domain::Meetings)
            }
            RecordKind::NewsSource | RecordKind::Story => Ok(Domain::News),
            RecordKind::BankLink
            | RecordKind::BankAccount
            | RecordKind::Txn
            | RecordKind::MoneyCategory
            | RecordKind::MoneyRule => Ok(Domain::Money),
            RecordKind::ScreenApp | RecordKind::ScreenCategory => Ok(Domain::ScreenTime),
            RecordKind::File | RecordKind::Album => Ok(Domain::Files),
            RecordKind::HealthSource
            | RecordKind::Workout
            | RecordKind::Medication
            | RecordKind::Dose
            | RecordKind::Condition
            | RecordKind::LabResult
            | RecordKind::HealthDocument
            | RecordKind::Allergy
            | RecordKind::Food
            | RecordKind::Meal => Ok(Domain::Health),
            // Proposed work, not a domain a tool list is offered for.
            RecordKind::Proposal => Err(()),
            // No tools read writing help yet. The feedback pass that will is
            // why it is kept -- see `crate::writing`.
            RecordKind::WritingAssist => Err(()),
        }
    }
}

/// Whether a domain's tools may be put in front of a model at all.
///
/// Not a setting, and not a confirmation. The distinction it draws is between
/// data that is *private* -- which is all of it, and which the assistant is
/// specifically for -- and data whose disclosure is the whole of its harm.
///
/// The reason this exists before the domain that needs it: prompt injection
/// already has a path in. A fetched web page, an imported calendar, an entry
/// somebody else wrote -- all of them reach the model's context, and a model
/// that can be talked into calling a tool can be talked into calling that one.
/// For a task list the worst case is a wrongly-created task. For a stored
/// password it is exfiltration, and no amount of confirming makes that a risk
/// worth carrying for the convenience of asking an assistant about it.
///
/// So a `Secret` domain is absent from [`available`], which is what both the
/// model and the palette read. There is no flag to turn it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sensitivity {
    /// Private, like everything here, and reachable by the assistant.
    Ordinary,
    /// Never offered to a model, whatever the settings say.
    Secret,
}

/// Whether what a write saves is read back later as the person's own wishes,
/// or as the assistant's own standing instructions.
///
/// A memory, a skill, a routine, a priority, a goal, a tracker's target, the
/// profile: each is read into the prompts of turns that come after it, where
/// it carries the person's authority. So a stranger who can get words into
/// one has got words into every conversation after it. That is what this
/// says about a tool, and it is read in two places:
///
/// - the chat gate asks the `keep` question before such a write once a
///   stranger's words are in the turn (`jatayu_service::agent::gate`), with
///   the whole text that would be saved;
/// - an MCP client may not make one at all ([`refused_over_mcp`]).
///
/// A field on the tool rather than a list beside the catalogue, for the
/// reason [`Tool::describe`] gives: a tool added next year without it fails
/// `every_write_says_whether_it_keeps` instead of shipping unasked.
#[derive(Clone, Copy)]
pub enum Keeps {
    /// Saves nothing a later turn reads as instructions or wishes: a task of
    /// the person's own, a note, an event, a mail draft.
    No,
    /// Always does: `remember`, `create_skill`, `set_priority`, `create_goal`.
    Always,
    /// Depends on the call: a task handed to the assistant or given a
    /// reminder steers what it does later; a task of the person's own does
    /// not.
    When(fn(&ToolContext<'_>, &Args<'_>) -> bool),
}

impl std::fmt::Debug for Keeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Keeps::No => "No",
            Keeps::Always => "Always",
            Keeps::When(_) => "When(..)",
        })
    }
}

/// What a read brings into the turn, for the taint that decides how much the
/// rest of the turn may do unasked.
///
/// Required on every read (`every_read_says_what_it_hears`), so that a new
/// read of mail, of a stranger's story or of what a background model wrote
/// cannot leave the turn believing it heard only the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hears {
    /// Only what the person wrote, or the vault's own figures: their notes,
    /// tasks, a count, a time.
    Own,
    /// Words a stranger wrote: a mail, a story, an invitation's description,
    /// a bank's memo, a transcript of other people. Arms the taint whenever
    /// it runs.
    Strangers,
    /// Words the assistant, a job, a meeting or a background model saved,
    /// any of which may carry what a stranger said to it. Arms the taint
    /// when the answer returned something.
    Saved,
    /// Records that each say who wrote them -- a note's or an entry's
    /// recorded origin. Arms the taint when a returned record was not
    /// written by the person.
    OriginMarked,
}

/// Whether what a delete removes goes to Recently deleted, where it can be
/// put back for the vault's retention period (see [`crate::trash`]).
///
/// What a typed request or a plain "yes" in a chat may approve on its own is
/// exactly this: a delete that can be undone. Anything else always asks.
#[derive(Clone, Copy)]
pub enum Recoverable {
    /// Gone for good, or not a delete at all.
    No,
    /// Always goes to Recently deleted.
    Yes,
    /// Depends on the call: an event on a calendar of the vault's own, or
    /// without guests, can be put back; one whose guests are told cannot.
    When(fn(&ToolContext<'_>, &Args<'_>) -> bool),
}

impl std::fmt::Debug for Recoverable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Recoverable::No => "No",
            Recoverable::Yes => "Yes",
            Recoverable::When(_) => "When(..)",
        })
    }
}

/// One thing the assistant can do.
#[derive(Clone, Copy)]
pub struct Tool {
    pub name: &'static str,
    /// What the model reads to decide whether this is the tool it wants.
    /// Written for that reader: what it does, when to reach for it, and what
    /// it will not do.
    pub description: &'static str,
    pub effect: Effect,
    pub domain: Domain,
    schema: fn() -> Value,
    run: fn(&ToolContext<'_>, &Args<'_>) -> Result<Value>,
    /// What a destructive call is about to act on, in the person's own
    /// words. `None` for a tool that destroys nothing, and for one that
    /// does but has nothing useful to say -- see [`describe`].
    ///
    /// A field on the tool rather than a name-matched list beside the
    /// catalogue, which is what this used to be: a destructive tool added
    /// without setting it fell through to a blank confirmation card, and
    /// nothing said so until the day it shipped. Data, not a naming
    /// convention -- the same argument [`Effect::Destructive`] makes for
    /// itself, applied to the one thing about it that used to live apart.
    describe: Option<fn(&ToolContext<'_>, &Args<'_>) -> Option<String>>,
    /// Parse this call's arguments and construct the finished record --  or,
    /// for a deletion or a send, the payload that names what it would act
    /// on -- without saving anything. `None` for a tool [`dispatch`] cannot
    /// turn into a proposal: while drafting, calling one refuses outright
    /// rather than running it or silently doing nothing. See [`Built`] and
    /// `docs/plans/dreaming.md`.
    build: Option<fn(&ToolContext<'_>, &Args<'_>) -> Result<Built>>,
    /// When a call to an otherwise [`Effect::Write`] or
    /// [`Effect::Destructive`] tool reaches somebody outside the vault after
    /// all -- and so must be confirmed the way an [`Effect::Outward`] one is.
    ///
    /// For a tool whose reach depends on its arguments rather than on what
    /// it is: `create_event` on the person's own calendar changes only their
    /// calendar, but the same call with guests on it has a server email each
    /// of them an invitation the moment it runs. Making every event
    /// `Outward` would put a card in front of "block out Friday afternoon";
    /// leaving it `Write` would send invitations nobody looked at. This is
    /// the third way: [`effect_for`] answers `Outward` for exactly the calls
    /// that reach people, and the gates in chat and MCP read that rather
    /// than [`Tool::effect`]. `None` for every tool whose effect is fixed.
    outward_when: Option<fn(&ToolContext<'_>, &Args<'_>) -> bool>,
    /// Whether this call runs for real while drafting, rather than becoming
    /// a proposal -- when the run allows it
    /// ([`Drafting::moves_directly`]). For the writes the person said should
    /// not need asking: moving when one of their own tasks is due or starts,
    /// and creating or moving their own time blocks. The same tool with any
    /// other argument -- a new title, a deletion -- is still a proposal, so
    /// this reads the arguments, not just the name. A call that runs this way
    /// records a [`crate::agent::changes::Change`] so it can be undone (see
    /// [`log_change`]). `None` for every tool that always proposes.
    direct_when: Option<fn(&ToolContext<'_>, &Args<'_>) -> bool>,
    /// When a call to an otherwise [`Effect::Write`] tool loses something
    /// that cannot be had back -- and so must be confirmed the way an
    /// [`Effect::Destructive`] one is.
    ///
    /// The sibling of [`Tool::outward_when`], for a write whose cost depends
    /// on its arguments: `update_note` that renames a note loses nothing,
    /// the same call with a `body` replaces every word that was there, with
    /// no undo. [`effect_for`] answers `Destructive` for exactly those calls.
    /// `None` for every tool whose effect is fixed.
    destructive_when: Option<fn(&ToolContext<'_>, &Args<'_>) -> bool>,
    /// For a write: whether what it saves steers later turns -- see
    /// [`Keeps`]. `None` on a read; required on every write.
    keeps: Option<Keeps>,
    /// For a read: what it brings into the turn -- see [`Hears`]. `None` on
    /// a write; required on every read.
    hears: Option<Hears>,
    /// For a delete: whether it can be undone from Recently deleted -- see
    /// [`Recoverable`]. [`Recoverable::No`] for everything else.
    recoverable: Recoverable,
    /// For a read whose answer may carry records of domains other than its
    /// own -- a memory written from a mail, a note of feedback about a
    /// meeting: every domain its answer may draw on, its own included. A
    /// caller withheld any of them ([`ToolContext::withheld`]) is not offered
    /// the tool. Empty means its own [`Tool::domain`] only. Required to be
    /// non-empty on every read in [`Domain::Agent`].
    draws_from: &'static [Domain],
}

/// What a tool's builder produced, on its way to becoming a
/// [`crate::proposal::Proposal`].
///
/// Everything a proposal needs beyond what [`crate::proposal::Proposal::new`]
/// already works out from the payload -- the caption a confirmation card
/// would have shown, and what the call was reacting to, if anything.
pub struct Built {
    pub payload: crate::proposal::Payload,
    /// The sentence [`describe`] would have shown for this call, or its own
    /// equivalent for a tool that does not delete anything -- "Create task:
    /// Book the dentist", "Change task: …", "Delete task: …".
    pub caption: String,
    /// What this reacts to, if it acts on a record that already exists:
    /// the task or note or memory an update or delete names, or -- for a
    /// planned block -- the task it was for. `None` for a call that makes
    /// something with nothing behind it yet.
    pub about: Option<crate::proposal::About>,
}

impl Tool {
    /// JSON Schema for this tool's arguments, in the shape every provider's
    /// function-calling API wants.
    pub fn parameters(&self) -> Value {
        (self.schema)()
    }

    /// Whether this tool can become a [`crate::proposal::Proposal`] instead
    /// of running, while drafting. A tool with no builder refuses outright
    /// rather than running for real or silently doing nothing -- see
    /// [`dispatch`].
    pub fn can_propose(&self) -> bool {
        self.build.is_some()
    }
}

impl std::fmt::Debug for Tool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tool").field("name", &self.name).field("effect", &self.effect).finish()
    }
}

/// Which non-person caller is driving a tool call, if any.
///
/// `None` on [`ToolContext::caller`] means the vault's owner is acting
/// directly -- the interface's own palette, a keyboard shortcut, a script
/// run through `run_tool` with nothing else set -- and is unrestricted by
/// anything in [`crate::account::AgentMailAccess`], which exists to gate an
/// *agent*, not the person whose vault it is. `Some` names which of the two
/// agents this is, so `agent::tools::mail` -- the one domain that reads it
/// today -- can read the matching switch off each account and stamp the
/// matching [`crate::mail::Origin`] on every write it makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// The chat assistant, in a named conversation.
    Assistant { conversation: ConversationId },
    /// An external agent over MCP, named by the device id it paired as.
    /// A plain `String` rather than a typed id: MCP clients are rows in
    /// `jatayu-server`'s own device registry, which this crate does not
    /// know about.
    Mcp { client: String },
}

/// The prefix `jatayu-server`'s device registry (`auth::Registry`) stamps
/// on the id of a device it minted specifically for an MCP client, so that
/// anything downstream can tell an MCP-issued device apart from an
/// ordinarily-paired one *without* trusting whatever a request's own body
/// happens to claim about itself.
///
/// This has to live here, in `jatayu-core`, rather than beside the
/// `Device` type it actually describes, in `jatayu-server`'s `auth`
/// module: `jatayu-service`'s `domains::meta::run_tool` -- the one place
/// that has to turn "which device authenticated this call" into "which
/// [`Caller`] this call may claim to be" -- cannot depend on
/// `jatayu-server`, which is built on top of it. `jatayu-core` is the
/// one crate both sides already share.
///
/// See `jatayu_service::domains::meta::WireCaller`'s module doc for the
/// vulnerability this exists to close: a request's body was previously the
/// *only* thing that said whether a call was MCP's or the vault owner's
/// own, and a body is exactly the thing an untrusted caller controls.
pub const MCP_DEVICE_ID_PREFIX: &str = "mcp:";

/// Whether `id` -- the device id carried by `jatayu_service::ctx::
/// Caller::Device`, as built by `jatayu-server`'s `auth::Registry` -- names
/// a device minted for an MCP client. See [`MCP_DEVICE_ID_PREFIX`].
pub fn is_mcp_device_id(id: &str) -> bool {
    id.starts_with(MCP_DEVICE_ID_PREFIX)
}

/// The tools an MCP client may not run: every one that makes the assistant
/// act, or remember, on its own.
///
/// A token's scopes say which *records* its holder may reach, and Money,
/// Screen time, Files and Health have to be named in it besides. A routine
/// sidesteps all of that: it is a prompt the assistant runs later as the
/// vault's owner, with every tool there is, and `list_runs` hands what it
/// said back. A memory, a skill or a line of the profile is read into every
/// conversation after it, and a note left in the assistant's own journal is
/// read by the next run on that day -- so each is a way for an outside model
/// to put words in the assistant's mouth, or to have the assistant fetch
/// what the token was never given. A proposal answered is the person's own
/// decision made for them.
///
/// So over MCP these are absent from the list and refused if called by name
/// -- `jatayu_server::mcp` does the first, [`dispatch`] the second for
/// every other door a tool call comes through -- and the person sets them up
/// in the app. A task for the assistant is the same thing in a different
/// tool, and is refused by `tasks::refuse_handing_over` instead, since a
/// task of the person's own is exactly what an MCP client is for.
///
/// `cancel_job` is deliberately not here: stopping work the person's own
/// assistant is doing starts and changes nothing. Changing a watch's rules
/// does the opposite -- `act` is something the assistant does at every look --
/// so `update_job` is, with the tools that start a watch or a project and the
/// one a project reports through.
pub const NOT_OVER_MCP: &[&str] = &[
    // Standing work: making it, changing it, running it, removing it.
    "create_routine",
    "update_routine",
    "delete_routine",
    "run_routine",
    "set_brief",
    // Background work.
    "start_research",
    "start_watch",
    "start_project",
    "update_job",
    "report_progress",
    // What it keeps and is told about the person.
    "remember",
    "confirm_memory",
    "forget",
    "file_memories",
    "write_memory_topic",
    "merge_memories",
    "retire_memory",
    "remove_memory_topic",
    "test_prediction",
    "mark_raised",
    "reject_memory",
    "update_profile",
    "create_skill",
    "update_skill",
    "delete_skill",
    // Its own notes to itself, which the next run reads as instructions.
    "write_own_journal",
    // What the assistant keeps and decides on its own: the note it reads back at
    // every pass, the priorities and pauses that steer it, when it looks in
    // next, and what it has said to the person and why.
    "write_picture",
    "set_priority",
    "set_next_wake",
    "add_pause",
    // The goals it drives: whether it drives one, why and how hard, the plan
    // and review it reads back every morning, and the question it asks for a
    // tracker. `goal_progress` is a read.
    "drive_goal",
    "set_goal_drive",
    "write_goal_plan",
    "review_goal",
    "set_check_in",
    // Its feedback to them -- a note, a look back, what they are working on,
    // the week's theme and the month's review. Reading what it has offered
    // (`feedback_record`) is a read, like `outreach_record`.
    "offer_feedback",
    "settle_feedback",
    "set_growth_focus",
    "set_week_theme",
    "write_month_review",
    // The person's answer to the assistant's own work.
    "accept_proposal",
    "decline_proposal",
    // Recently deleted holds entries of every domain, so only the person's own
    // whole copy of the app revives them. (`list_deleted` is a read, and a
    // token withheld any domain is not offered it -- see its `draws_from`.)
    "restore_deleted",
];

/// The destructive tools a dream runs for real, with nobody there to ask:
/// letting go of a memory of its own, and of a topic nothing needs. Each is
/// kept as a [`crate::agent::changes::Change`] with what it removed, and
/// refuses the person's own words, so it is undone in one tap; every other
/// destructive call still stops for a yes. The run has to name the tool in
/// [`Drafting::direct`] besides.
pub const A_DREAM_LETS_GO: &[&str] = &["retire_memory", "remove_memory_topic"];

/// Whether `name` is one of [`NOT_OVER_MCP`].
pub fn is_not_over_mcp(name: &str) -> bool {
    NOT_OVER_MCP.contains(&name)
}

/// What an MCP client is told when it asks for one of [`NOT_OVER_MCP`]. One
/// sentence, so it reads the same whichever layer refused.
pub fn not_over_mcp_message(name: &str) -> String {
    format!(
        "{name} changes what the assistant does on its own or remembers, so it is set up in the \
         app by the person, not over MCP. Ask them to do it there."
    )
}

/// The type behind [`ToolContext::mail_rate_limit`], named so the field
/// itself does not spell out a function pointer inline -- clippy's own
/// `type_complexity` lint, and a reader's, agree that a closure type is
/// worth a name once it has an argument and a `Result` in it.
pub type MailRateLimit<'a> = dyn Fn(&crate::mail::Origin) -> Result<()> + 'a;

/// The type behind [`ToolContext::invite_responder`].
///
/// `jatayu-core` has no dependency on `jatayu-mail` or `calcard` -- the
/// crates that actually know how to read a `text/calendar` part and build
/// an iTIP `REPLY` -- so `respond_to_invite` (in `agent::tools::mail`)
/// cannot do that work itself. Instead it calls back through this closure,
/// which the service builds over the very same function its own
/// `respond_to_invite` command wraps
/// (`jatayu_service::domains::mail::respond_to_invite_inner`), so the
/// tool and a person's own click run identical code. The arguments are the
/// message carrying the invitation, the chosen response, an optional
/// comment for the organiser, and the [`crate::mail::Origin`] the write
/// should be stamped with -- everything [`crate::mail::AttendeeResponse`]
/// and the rest of this crate already know how to name, so the type is
/// nameable here without core learning what an `ICalendar` is.
pub type InviteResponder<'a> = dyn Fn(
        crate::id::MailMessageId,
        crate::mail::AttendeeResponse,
        Option<String>,
        crate::mail::Origin,
    ) -> Result<()>
    + 'a;

/// The calendar tools' way out to an account's server, behind
/// [`ToolContext::calendar_writer`].
///
/// `jatayu-core` has no way to reach the network -- see the crate docs --
/// so `create_event` and its siblings cannot talk to Google, Graph or a
/// CalDAV server themselves. The service implements this over the very same
/// functions its own `create_event`, `load_event`, `update_event` and
/// `delete_event` commands call, so a tool and a person's own click run
/// identical code, the way [`InviteResponder`] already does for answering an
/// invitation. Each method blocks until the server has answered: a tool body
/// already runs on a blocking thread.
pub trait CalendarWriter {
    /// Put `draft` on an account's calendar. Answers the new event's first
    /// occurrence once the calendar has synced it back, if it has.
    fn create(
        &self,
        calendar: crate::id::CalendarId,
        draft: &crate::calendar::EventDraft,
    ) -> Result<Option<crate::calendar::Event>>;
    /// Read one event fresh from its server, ready to be changed.
    fn load(&self, event: crate::id::EventId) -> Result<crate::calendar::EditableEvent>;
    fn update(
        &self,
        event: crate::id::EventId,
        draft: &crate::calendar::EventDraft,
        scope: crate::calendar::EventScope,
    ) -> Result<()>;
    fn delete(&self, event: crate::id::EventId, scope: crate::calendar::EventScope) -> Result<()>;
}

/// Everything a tool needs that is not one of its arguments.
pub struct ToolContext<'a> {
    pub vault: &'a Vault,
    /// Today in the person's own time zone. Passed in rather than read from
    /// the clock so that "due tomorrow" is a test rather than a thing that
    /// works until midnight.
    pub today: Date,
    /// IANA zone, for filing an entry.
    pub tz: &'a str,
    /// The thread this call belongs to, so a memory can record where it came
    /// from. `None` outside a conversation — a script, or a test.
    pub conversation: Option<ConversationId>,
    /// Whether this call is part of a scheduled run with nobody watching.
    ///
    /// One tool reads it: `create_routine`, which refuses. A routine that
    /// makes routines, running every morning, is a way to wake up owning
    /// forty of them that nobody asked for. `send_draft` reads it too, for
    /// the very same reason.
    pub unattended: bool,
    /// Whether this call is part of the turn that comes back with a finished
    /// job's answer: begun by the application, not the person, and handed
    /// what the job read on strangers' pages. Not `unattended` -- the person
    /// may be there to be asked -- but nobody asked for what it does either.
    /// `create_task` and `update_task` read it, to refuse giving the
    /// assistant work for later.
    pub follow_up: bool,
    /// Who this call is being made on behalf of, if not the vault's owner
    /// acting directly. See [`Caller`].
    pub caller: Option<Caller>,
    /// Domains whose records this caller may not see, even through a tool
    /// of another domain that could reach them -- a tracker counting a
    /// Health metric or a screen-time total, a routine's report, a
    /// conversation. Empty for the vault's owner and the assistant in a
    /// conversation; a job's turn withholds Money, Screen time, Files and
    /// Health, and an MCP client every domain it must name and did not. A
    /// tool that could hand over such a record checks
    /// [`ToolContext::withholds`] and leaves it out.
    pub withheld: &'a [Domain],
    /// Mail's search index, if this vault's mail storage opened cleanly this
    /// session -- `jatayu_service::Service::mail_index`'s own view, handed
    /// down rather than reached for here, since the core has no notion of a
    /// running service to ask. `None` is read as "nothing to search" by
    /// `search_mail`, never as an error -- the same tolerance every other
    /// caller of [`crate::mailsearch::MailSearch::rebuild_needed`] already
    /// has for a derived structure that can always be rebuilt.
    pub mail_search: Option<&'a dyn crate::mailsearch::MailSearch>,
    /// Documents' text and search index -- `jatayu_service::documents`'
    /// own, handed down for the same reason [`ToolContext::mail_search`] is.
    /// `None` makes the document tools answer "not available right now".
    pub documents: Option<&'a dyn crate::documents::Documents>,
    /// The provider the assistant is actually configured to use right now,
    /// compared against
    /// [`crate::account::Account::assistant_provider_acknowledged`] by
    /// [`crate::llm::ModelSettings::acknowledgement_name`]. `None` for
    /// every caller but the assistant, since nothing else reads it.
    pub assistant_provider: Option<String>,
    /// The one gate a mail write's enqueue passes through before it reaches
    /// the outbox, wired to
    /// `jatayu_service::Service::check_mail_rate_limit` by whichever of
    /// `agent.rs` or `meta.rs` built this context. Takes the
    /// [`crate::mail::Origin`] the write is about to enqueue with. `None`
    /// for the vault's owner acting directly and for a test that does not
    /// need one -- see
    /// [`crate::mail::Origin::is_rate_limited`](crate::mail::Origin) for why
    /// a person is never checked against it at all.
    pub mail_rate_limit: Option<&'a MailRateLimit<'a>>,
    /// Called once, with the account touched, after every mail tool's write
    /// actually lands -- wired to
    /// `jatayu_service::Service::notify_mail_write` by whichever of
    /// `agent.rs` or `meta.rs` built this context, exactly the way
    /// [`ToolContext::mail_rate_limit`] already is.
    ///
    /// What wakes that account's sync task the moment an assistant or MCP
    /// write enqueues an outbox op, and invalidates the cached unread
    /// counts `mail_unread_cache` answers from, the same two things
    /// `jatayu_service::domains::mail`'s own `batch_op` and `send_draft`
    /// already do for a person's own click. Before this field existed the
    /// tools in `agent::tools::mail` wrote straight through the vault and
    /// stopped there, so a person watching the inbox would not see an
    /// assistant's archive, nor an unread count it changed, until whatever
    /// unrelated event next happened to refresh either. `None` for the
    /// vault's owner acting directly (nothing here needs waking on its own
    /// behalf -- the interface already reacts to its own writes) and for a
    /// test with nothing wired up.
    pub after_mail_write: Option<&'a dyn Fn(crate::id::AccountId)>,
    /// The one gate `respond_to_invite` passes an answer through to actually
    /// build and queue the iTIP `REPLY` -- see [`InviteResponder`]. `None`
    /// for the vault's owner acting directly (that path is
    /// `jatayu_service::domains::mail::respond_to_invite`, which needs no
    /// tool at all) and for a test that has nothing wired up, in which case
    /// the tool refuses with "not available right now" rather than
    /// panicking on a missing hook.
    pub invite_responder: Option<&'a InviteResponder<'a>>,
    /// How `create_event`, `update_event` and `delete_event` reach an
    /// account's calendar -- see [`CalendarWriter`]. `None` for a test or a
    /// caller with nothing wired up, in which case those tools still put an
    /// event on this computer and refuse an account's calendar with "not
    /// available right now" rather than panicking on a missing hook.
    pub calendar_writer: Option<&'a dyn CalendarWriter>,
    /// Set when this call is part of work nobody asked for -- today, a dream.
    ///
    /// While it is set, a `Write` or `Destructive` tool builds its record and
    /// hands it to the vault as a [`crate::proposal::Proposal`] instead of
    /// saving it. `None` for everyone else, which is every caller that
    /// existed before dreaming did. See `docs/plans/dreaming.md`.
    pub drafting: Option<Drafting>,
}

/// How a drafting call is made. See [`ToolContext::drafting`].
#[derive(Debug, Clone, Default)]
pub struct Drafting {
    /// Who the proposals are recorded as made by.
    pub source: Option<crate::proposal::ProposalSource>,
    /// Tools that run for real even while drafting -- a dream's one note.
    /// The caller is responsible for any budget on them.
    pub direct: Vec<&'static str>,
    /// How many proposals this source may make in total. `None` is no cap
    /// beyond the vault's own on pending proposals.
    pub max_proposals: Option<usize>,
    /// Which run of the nightly dream this is, when it is one that plans the
    /// person's day -- see [`crate::agent::proactive`]. The service offers
    /// either the web, to prepare work with; a daytime one also senses the
    /// moment and may reach the person. `None` for every other drafting run,
    /// the weekly and monthly dreams among them.
    pub pass: Option<crate::agent::proactive::Pass>,
    /// Whether this run may move the person's own schedule without asking:
    /// the calls a tool's `direct_when` allows run for real, each recorded as
    /// an undoable [`crate::agent::changes::Change`]. On for every dream and
    /// daytime run; off by default, so a caller that only wants proposals
    /// gets only proposals.
    pub moves_directly: bool,
}

/// The name of the optional argument every writing tool accepts while
/// drafting: one line on why the proposal is being made.
pub const WHY_ARG: &str = "why";

impl Tool {
    /// The tool's argument schema as offered to a caller that is drafting:
    /// the same, plus an optional [`WHY_ARG`] on every tool that writes.
    pub fn parameters_for(&self, drafting: bool) -> Value {
        let mut schema = self.parameters();
        if drafting
            && self.effect != Effect::Read
            && let Some(props) = schema.get_mut("properties").and_then(Value::as_object_mut)
        {
            props.insert(
                WHY_ARG.to_string(),
                serde_json::json!({
                    "type": "string",
                    "description": "One short sentence, shown to the person beside the \
                        proposal: why you are proposing this, with the evidence."
                }),
            );
        }
        schema
    }
}

impl<'a> ToolContext<'a> {
    /// A context with nothing wired beyond what every tool needs: the
    /// vault, and today's date in the caller's own zone. Every other field
    /// starts at its "nobody asked" value -- `None`, or `false` for
    /// `unattended` -- and each `with_*` below turns one on.
    ///
    /// The one constructor every caller builds a [`ToolContext`] through,
    /// so a field this struct gains later is a decision made once, here,
    /// rather than copied by hand into `ConfirmGate::describe`,
    /// `ConfirmGate::park` and the two `run_tool`s that used to build one
    /// from a bare struct literal apiece.
    pub fn new(vault: &'a Vault, today: Date, tz: &'a str) -> Self {
        Self {
            vault,
            today,
            tz,
            conversation: None,
            unattended: false,
            follow_up: false,
            caller: None,
            withheld: &[],
            mail_search: None,
            documents: None,
            assistant_provider: None,
            mail_rate_limit: None,
            after_mail_write: None,
            invite_responder: None,
            calendar_writer: None,
            drafting: None,
        }
    }

    /// The thread this call belongs to. See [`ToolContext::conversation`].
    pub fn with_conversation(mut self, conversation: ConversationId) -> Self {
        self.conversation = Some(conversation);
        self
    }

    /// Whether this call is part of a scheduled run with nobody watching.
    /// See [`ToolContext::unattended`].
    pub fn with_unattended(mut self, unattended: bool) -> Self {
        self.unattended = unattended;
        self
    }

    /// Whether this call is part of a finished job's follow-up. See
    /// [`ToolContext::follow_up`].
    pub fn with_follow_up(mut self, follow_up: bool) -> Self {
        self.follow_up = follow_up;
        self
    }

    /// Who this call is being made on behalf of. See [`ToolContext::caller`].
    pub fn with_caller(mut self, caller: Caller) -> Self {
        self.caller = Some(caller);
        self
    }

    /// Domains this caller may not see. See [`ToolContext::withheld`].
    pub fn with_withheld(mut self, withheld: &'a [Domain]) -> Self {
        self.withheld = withheld;
        self
    }

    /// Whether `domain`'s records are kept from this caller. See
    /// [`ToolContext::withheld`].
    pub fn withholds(&self, domain: Domain) -> bool {
        self.withheld.contains(&domain)
    }

    /// Whether the assistant's own writing -- a note it started, a page of its
    /// own journal -- is left out for this caller.
    ///
    /// It is for an MCP client that is kept from some domain, and for no one
    /// else. What the assistant wrote was written with every tool there is,
    /// so it may quote a domain the token was never given -- and the tools
    /// that return a note's text would hand it over as readily as `list_runs`
    /// does. A job's turn is withheld from the same domains and must still
    /// read, and rewrite, the notes it made itself, so this is keyed on the
    /// caller and not on [`ToolContext::withheld`] alone.
    pub fn hides_assistants_writing(&self) -> bool {
        matches!(self.caller, Some(Caller::Mcp { .. })) && !self.withheld.is_empty()
    }

    /// The line a tool puts where it left out text because of
    /// [`ToolContext::withheld`]: what was left out is the assistant's own
    /// writing, which may quote any domain, and which of them this caller may
    /// not see.
    pub fn withheld_note(&self) -> String {
        let names: Vec<&str> = self.withheld.iter().map(|d| d.label()).collect();
        format!(
            "left out: it was written by the assistant and may quote {}, which this \
             connection may not see",
            names.join(", ")
        )
    }

    /// Mail's search index, already the `Option` every caller has it as --
    /// `Service::mail_index` answers `None` when this vault's mail storage
    /// did not open cleanly this session, which is not a "did not ask"
    /// this builder should turn into one. See [`ToolContext::mail_search`].
    pub fn with_mail_search(
        mut self,
        mail_search: Option<&'a dyn crate::mailsearch::MailSearch>,
    ) -> Self {
        self.mail_search = mail_search;
        self
    }

    /// Documents' text and index. See [`ToolContext::documents`].
    pub fn with_documents(
        mut self,
        documents: Option<&'a dyn crate::documents::Documents>,
    ) -> Self {
        self.documents = documents;
        self
    }

    /// The provider the assistant is configured to use right now. See
    /// [`ToolContext::assistant_provider`].
    pub fn with_assistant_provider(mut self, provider: String) -> Self {
        self.assistant_provider = Some(provider);
        self
    }

    /// The gate a mail write's enqueue passes through. See
    /// [`ToolContext::mail_rate_limit`].
    pub fn with_mail_rate_limit(mut self, rate_limit: &'a MailRateLimit<'a>) -> Self {
        self.mail_rate_limit = Some(rate_limit);
        self
    }

    /// Called once a mail tool's write actually lands. See
    /// [`ToolContext::after_mail_write`].
    pub fn with_after_mail_write(mut self, hook: &'a dyn Fn(crate::id::AccountId)) -> Self {
        self.after_mail_write = Some(hook);
        self
    }

    /// The gate `respond_to_invite` builds and queues an iTIP `REPLY`
    /// through. See [`ToolContext::invite_responder`].
    pub fn with_invite_responder(mut self, responder: &'a InviteResponder<'a>) -> Self {
        self.invite_responder = Some(responder);
        self
    }

    /// How the calendar tools reach an account's server. See
    /// [`ToolContext::calendar_writer`].
    pub fn with_calendar_writer(mut self, writer: &'a dyn CalendarWriter) -> Self {
        self.calendar_writer = Some(writer);
        self
    }

    /// Set when this call is part of work nobody asked for. See
    /// [`ToolContext::drafting`].
    pub fn with_drafting(mut self, drafting: Option<Drafting>) -> Self {
        self.drafting = drafting;
        self
    }

    /// Now, in the zone this context was built with.
    ///
    /// Built from `today` and the zone rather than from the clock, so a tool
    /// that says when something will next happen agrees with the one that
    /// says what is due today.
    pub fn now(&self) -> jiff::Zoned {
        jiff::Timestamp::now().to_zoned(self.zone())
    }

    /// The person's own zone, which every time the model is told is shown in.
    pub fn zone(&self) -> jiff::tz::TimeZone {
        zone_of(self.tz)
    }
}

// ---- arguments ----------------------------------------------------------

/// A tool's arguments, as the model produced them.
///
/// The accessors exist for their *error messages*. A tool call is answered by
/// sending the failure back to the model, which then tries again, so an
/// error here is not a log line — it is a prompt. `"add_task: due_date must
/// be a date like 2026-09-14, got \"next friday\""` gets a corrected call on
/// the next turn; serde's `invalid type: string` does not.
pub struct Args<'a> {
    tool: &'static str,
    value: &'a Value,
}

impl<'a> Args<'a> {
    pub fn new(tool: &'static str, value: &'a Value) -> Self {
        Self { tool, value }
    }

    /// The name of the tool these arguments were given to.
    pub fn tool(&self) -> &'static str {
        self.tool
    }

    fn bad(&self, msg: impl std::fmt::Display) -> Error {
        Error::Invalid(format!("{}: {msg}", self.tool))
    }

    fn get(&self, key: &str) -> Option<&'a Value> {
        // `null` is treated as absent throughout. Models emit it constantly
        // for optional arguments they have nothing to say about, and a
        // schema-correct `{"project_id": null}` must mean "no project"
        // rather than "a project whose id is null".
        self.value.get(key).filter(|v| !v.is_null())
    }

    pub fn opt_str(&self, key: &str) -> Option<&'a str> {
        self.get(key)?.as_str().filter(|s| !s.trim().is_empty())
    }

    pub fn str(&self, key: &str) -> Result<&'a str> {
        self.opt_str(key).ok_or_else(|| self.bad(format!("`{key}` is required")))
    }

    pub fn opt_bool(&self, key: &str) -> Option<bool> {
        self.get(key)?.as_bool()
    }

    pub fn bool_or(&self, key: &str, default: bool) -> bool {
        self.opt_bool(key).unwrap_or(default)
    }

    pub fn opt_u32(&self, key: &str) -> Option<u32> {
        let v = self.get(key)?;
        // Numbers arrive as numbers, but a model that has been asked for a
        // string once will send `"30"` forever afterwards. Both are the
        // same intent and neither is worth a failed turn.
        v.as_u64()
            .or_else(|| v.as_str()?.trim().parse().ok())
            .map(|n| n.min(u32::MAX as u64) as u32)
    }

    pub fn opt_f64(&self, key: &str) -> Option<f64> {
        let v = self.get(key)?;
        v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
    }

    /// A capped, defaulted result count.
    ///
    /// Every listing tool goes through this. The cap is not politeness: each
    /// row is sent to the model and paid for, and a model that asks for ten
    /// thousand tasks has made a mistake this turns into a partial answer
    /// rather than a bill.
    pub fn limit(&self) -> u32 {
        self.opt_u32("limit").unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
    }

    /// Whether `key` was actually named in this call, with a non-null
    /// value -- `[]` counts, `null` and an absent key do not.
    ///
    /// What tells "omitted" apart from "sent as an empty list" for a field
    /// like `update_draft`'s `bcc`, which [`Args::strings`] alone cannot:
    /// an omitted `bcc` and an explicit `"bcc": []` both read back as an
    /// empty `Vec` from that method, so a caller that needs to *clear* a
    /// list -- remove every Bcc a previous call added -- has no way to say
    /// so if the two are conflated. This checks the raw JSON for the key's
    /// presence instead of asking what it decoded to.
    pub fn has_key(&self, key: &str) -> bool {
        self.value.get(key).is_some_and(|v| !v.is_null())
    }

    pub fn strings(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            // A single string where a list was asked for is the most common
            // shape error a model makes, and it is unambiguous.
            Some(Value::String(s)) => {
                s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn opt_date(&self, key: &str) -> Result<Option<Date>> {
        let Some(raw) = self.opt_str(key) else { return Ok(None) };
        raw.trim().parse::<Date>().map(Some).map_err(|_| {
            self.bad(format!(
                "`{key}` must be a calendar date like 2026-09-14, got {raw:?}. \
                 Work out relative dates yourself from today's date in your instructions."
            ))
        })
    }

    pub fn date(&self, key: &str) -> Result<Date> {
        self.opt_date(key)?.ok_or_else(|| self.bad(format!("`{key}` is required")))
    }

    /// A time of day, as `HH:MM` in 24-hour time -- the same shape
    /// `create_time_block`'s `start_time` and `end_time` already ask for.
    pub fn opt_time(&self, key: &str) -> Result<Option<jiff::civil::Time>> {
        let Some(raw) = self.opt_str(key) else { return Ok(None) };
        raw.trim()
            .parse::<jiff::civil::Time>()
            // `09:00` is what the schema asks for and has no seconds; the
            // parser wants them, so the common form is tried with them added.
            .or_else(|_| format!("{}:00", raw.trim()).parse::<jiff::civil::Time>())
            .map(Some)
            .map_err(|_| self.bad(format!("`{key}` must be a time like 09:30, got {raw:?}")))
    }

    /// Parse an id, saying what kind was wanted.
    ///
    /// The message matters more here than anywhere: a model that has been
    /// handed a project id and a task id in the same reply will eventually
    /// use one where the other belongs, and being told which is what makes
    /// the next turn right.
    pub fn opt_id<T>(&self, key: &str, kind: &str) -> Result<Option<T>>
    where
        T: std::str::FromStr,
    {
        let Some(raw) = self.opt_str(key) else { return Ok(None) };
        raw.trim().parse::<T>().map(Some).map_err(|_| {
            self.bad(format!(
                "`{key}` must be a {kind} id, got {raw:?}. \
                 List or search for the {kind} first and use the id it gives you."
            ))
        })
    }

    pub fn id<T>(&self, key: &str, kind: &str) -> Result<T>
    where
        T: std::str::FromStr,
    {
        self.opt_id(key, kind)?.ok_or_else(|| self.bad(format!("`{key}` is required")))
    }

    /// `area_id`, or `role_id` where a call still spells it the way it was
    /// spelled before areas were renamed from roles: a pending approval saved
    /// then, a client holding the old schema, a model copying an earlier turn
    /// of the thread. Ignoring the old name would let such a call report
    /// success having moved or filed nothing.
    pub fn opt_area(&self) -> Result<Option<AreaId>> {
        match self.opt_id("area_id", "area")? {
            Some(id) => Ok(Some(id)),
            None => self.opt_id("role_id", "area"),
        }
    }

    /// [`opt_area`](Args::opt_area), required.
    pub fn area(&self) -> Result<AreaId> {
        self.opt_area()?.ok_or_else(|| self.bad("`area_id` is required"))
    }

    /// Parse an enum from its wire spelling, listing the alternatives.
    pub fn opt_enum<T: DeserializeOwned>(&self, key: &str, allowed: &[&str]) -> Result<Option<T>> {
        let Some(raw) = self.opt_str(key) else { return Ok(None) };
        // Case-insensitive: the schema says `todo` and models write `Todo`.
        let lowered = Value::String(raw.trim().to_lowercase());
        serde_json::from_value(lowered).map(Some).map_err(|_| {
            self.bad(format!("`{key}` must be one of {}, got {raw:?}", allowed.join(", ")))
        })
    }

    /// A `from`/`to` date window, defaulted around today when the model
    /// leaves either end unsaid.
    ///
    /// Every reporting tool needs one of these and used to carry its own
    /// copy of the same three lines: default one end from the other, then
    /// refuse a window that runs backwards. `default` says which way an
    /// unset half grows -- forward from today for "what is coming up",
    /// back from today for "how has this been lately" -- which is the one
    /// thing that actually varies between callers.
    pub fn window(&self, ctx: &ToolContext<'_>, default: Window) -> Result<(Date, Date)> {
        let (from, to) = match default {
            Window::Ahead(days) => {
                let from = self.opt_date("from")?.unwrap_or(ctx.today);
                let to = self.opt_date("to")?.unwrap_or_else(|| {
                    from.checked_add(jiff::Span::new().days(i64::from(days))).unwrap_or(from)
                });
                (from, to)
            }
            Window::Back(days) => {
                let to = self.opt_date("to")?.unwrap_or(ctx.today);
                let from = self.opt_date("from")?.unwrap_or_else(|| {
                    to.checked_sub(jiff::Span::new().days(i64::from(days))).unwrap_or(to)
                });
                (from, to)
            }
        };
        if to < from {
            return Err(self.bad("`to` is before `from`"));
        }
        Ok((from, to))
    }
}

/// Which way an unset half of an [`Args::window`] grows from today.
pub enum Window {
    /// Forward: a calendar-shaped question about what is coming up.
    Ahead(u32),
    /// Back: a history-shaped question about how something has been.
    Back(u32),
}

/// Rows a listing tool returns when the model does not say.
pub const DEFAULT_LIMIT: u32 = 50;

/// Most rows any listing tool will return, whatever it was asked for.
pub const MAX_LIMIT: u32 = 200;

// ---- schema helpers -----------------------------------------------------

fn schema(props: Vec<(&str, Value)>, required: &[&str]) -> Value {
    let mut map = serde_json::Map::new();
    for (k, v) in props {
        map.insert(k.to_string(), v);
    }
    json!({
        "type": "object",
        "properties": Value::Object(map),
        "required": required,
        // Providers that support strict function calling reject unknown
        // arguments, which is what stops a model quietly inventing a filter
        // this code would ignore and reporting a result it did not get.
        "additionalProperties": false,
    })
}

fn empty_schema() -> Value {
    schema(vec![], &[])
}

fn text(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}

fn one_of(desc: &str, values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values, "description": desc })
}

fn number(desc: &str) -> Value {
    json!({ "type": "integer", "description": desc })
}

fn decimal(desc: &str) -> Value {
    json!({ "type": "number", "description": desc })
}

fn flag(desc: &str) -> Value {
    json!({ "type": "boolean", "description": desc })
}

fn list(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": desc })
}

fn day(desc: &str) -> Value {
    json!({ "type": "string", "description": format!("{desc} Format: YYYY-MM-DD.") })
}

fn limit_arg() -> (&'static str, Value) {
    ("limit", number("Most rows to return. Defaults to 50, capped at 200."))
}

/// Read `goal_id`/`area_id` off a call into the [`Purpose`] it names,
/// checking that whichever was given still exists before anything is built
/// against it -- the same reasoning `tasks::resolve_project` gives for a
/// project id. Shared by every tool that lets a model file a record against
/// a goal or an area directly: `create_task`, `update_task` and
/// `create_time_block`.
///
/// `Ok(None)` when neither is given, which the caller reads as "leave the
/// purpose alone" on an update and "no purpose" on a create.
fn resolve_purpose(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Option<Purpose>> {
    let goal_id: Option<GoalId> = args.opt_id("goal_id", "goal")?;
    let area_id: Option<AreaId> = args.opt_area()?;
    match (goal_id, area_id) {
        (Some(_), Some(_)) => Err(args.bad("give only one of `goal_id` or `area_id`")),
        (Some(id), None) => {
            ctx.vault.goal(id).map_err(|_| {
                Error::Invalid(format!(
                    "no goal with id {id}. Call list_goals and use an id from it."
                ))
            })?;
            Ok(Some(Purpose::Goal { id }))
        }
        (None, Some(id)) => {
            ctx.vault.area(id).map_err(|_| {
                Error::Invalid(format!(
                    "no area with id {id}. Call list_areas and use an id from it."
                ))
            })?;
            Ok(Some(Purpose::Area { id }))
        }
        (None, None) => Ok(None),
    }
}

/// Cut a string to at most `max` characters -- never bytes, since a
/// multi-byte character sliced in half is not a shorter string but a
/// corrupt one. Shared by every cap on what a model writes freehand: a
/// proposal's `why` today.
fn truncate_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// What a mutating tool says when it worked.
///
/// Uniform on purpose. The model has to tell the person what happened, and a
/// shape that always carries the human-readable name means it never has to
/// quote a UUID at somebody to prove it did something.
fn done(action: &str, kind: &str, name: &str, id: String) -> Result<Value> {
    Ok(json!({ "ok": true, "action": action, "kind": kind, "name": name, "id": id }))
}

// ---- per-entity mechanics ------------------------------------------------
//
// Every domain's `get_x`/`update_x`/`delete_x` starts the same way: parse an
// id argument, load the record it names, and -- for a delete -- say what
// went. The four helpers below are that shape, parameterised over how a
// record is fetched and named; what a tool actually *does* with the record
// stays in the domain file that calls them. `noun` is usually
// [`RecordKind::not_found_noun`], spelled out at each call site rather than
// read from a `RecordKind` here, so a tool whose model-facing name differs
// from the kind's own -- `create_time_block`'s "time block", not "block" --
// is free to say so without these helpers knowing about the exception.

/// Parse `key` as an id and load the record it names -- the first two lines
/// of nearly every `run_get_x`, `run_update_x`, `build_update_x`,
/// `run_delete_x` and `build_delete_x`, collapsed to one call.
fn load_by_id<Id, T>(
    args: &Args<'_>,
    key: &str,
    noun: &str,
    get: impl FnOnce(Id) -> Result<T>,
) -> Result<T>
where
    Id: std::str::FromStr,
{
    get(args.id(key, noun)?)
}

/// The same, for a `describe_delete_x`: an id that might not have arrived
/// yet, or might not parse, while the model is still choosing its
/// arguments. `None` rather than an error whenever the id is missing,
/// invalid, or names nothing -- the same "say nothing rather than something
/// wrong" every `describe_delete_x` already had.
fn describe_by_id<Id, T>(
    args: &Args<'_>,
    key: &str,
    noun: &str,
    get: impl FnOnce(Id) -> Result<T>,
    name: impl FnOnce(T) -> String,
) -> Option<String>
where
    Id: std::str::FromStr,
{
    let id: Id = args.opt_id(key, noun).ok()??;
    get(id).ok().map(name)
}

/// The mechanical half of a `run_delete_x`: parse the id, read the record so
/// the reply can name what went, delete it, and reply the way every
/// deleting tool replies. `get` and `remove` stay separate closures because
/// there is no delete generic over every domain to call instead of them --
/// see the refactor plan's "Out of scope" table on a generic `RecordStore`.
fn run_delete<Id, T>(
    args: &Args<'_>,
    key: &str,
    noun: &str,
    get: impl FnOnce(Id) -> Result<T>,
    remove: impl FnOnce(Id) -> Result<()>,
    name: impl FnOnce(T) -> String,
) -> Result<Value>
where
    Id: std::str::FromStr + std::fmt::Display + Copy,
{
    let id: Id = args.id(key, noun)?;
    let record = get(id)?;
    remove(id)?;
    done("deleted", noun, &name(record), id.to_string())
}

/// The mechanical half of a `build_delete_x`: read the record so the
/// caption can name what would go, then build the `Payload::Delete` a
/// proposal carries.
fn delete_built<Id, T>(
    args: &Args<'_>,
    key: &str,
    noun: &str,
    kind: crate::proposal::ProposalKind,
    about: crate::proposal::AboutKind,
    get: impl FnOnce(Id) -> Result<T>,
    caption: impl FnOnce(T) -> String,
) -> Result<Built>
where
    Id: std::str::FromStr + std::fmt::Display + Copy,
{
    let id: Id = args.id(key, noun)?;
    let record = get(id)?;
    Ok(Built {
        payload: crate::proposal::Payload::Delete { kind, id: id.to_string() },
        caption: caption(record),
        about: Some(crate::proposal::About { kind: about, id: id.to_string() }),
    })
}

// ---- the catalogue ------------------------------------------------------

/// Every tool that exists, in catalogue order: orientation first, then the
/// domains in the order someone would work through them. Built once, from
/// each domain's own `TOOLS` slice, so the concatenation happens a single
/// time no matter how often the assistant asks what it can do.
fn all() -> &'static [Tool] {
    static ALL: OnceLock<Vec<Tool>> = OnceLock::new();
    ALL.get_or_init(|| {
        [
            journals::TOOLS,
            notes::TOOLS,
            tasks::TOOLS,
            time::TOOLS,
            calendar::TOOLS,
            library::TOOLS,
            trackers::TOOLS,
            purpose::TOOLS,
            drive::TOOLS,
            routines::TOOLS,
            jobs::TOOLS,
            proposals::TOOLS,
            memory::TOOLS,
            conversations::TOOLS,
            skills::TOOLS,
            mail::TOOLS,
            meetings::TOOLS,
            news::TOOLS,
            listening::TOOLS,
            money::TOOLS,
            screentime::TOOLS,
            files::TOOLS,
            documents::TOOLS,
            health::TOOLS,
            proactive::TOOLS,
            growth::TOOLS,
            trash::TOOLS,
        ]
        .concat()
    })
}

/// Every tool that exists.
///
/// Order is the order the model sees them in, and it is not arbitrary:
/// orientation first, then the domains in the order someone would work
/// through them. A model choosing between thirty names does better when the
/// list reads like a table of contents than when it reads like a hash map.
pub fn catalog() -> &'static [Tool] {
    all()
}

/// The tools this vault can actually offer, given what its backend stores.
///
/// The vault's owner's own view: every domain the backend carries, mail
/// included with nothing further asked of it. A caller that is an *agent*
/// rather than the vault's owner wants [`available_for`] instead.
pub fn available(vault: &Vault) -> Vec<&'static Tool> {
    available_for(vault, None, None)
}

/// As [`available`], filtered further for one caller.
///
/// Every caller is kept from the tools of an app the person switched off
/// ([`Domain::app`]): the assistant, a routine, a job and a client over MCP
/// alike, since all of them act for that person.
///
/// Every domain but [`Domain::Mail`] answers the whole question from the
/// backend alone, the same as [`available`] -- `caller` and
/// `assistant_provider` change nothing for them. Mail is different: a tool
/// no account permits `caller` to use at all is hidden rather than offered
/// and refused, on the same reasoning
/// [`Sensitivity::Secret`](Sensitivity::Secret) is hidden rather than
/// refused -- a model that is never told a tool exists cannot be talked
/// into calling it. See `agent::tools::mail::offered_to` for exactly what
/// "permits" means per tool.
///
/// `caller: None` reads as the vault's owner acting directly, unrestricted;
/// `assistant_provider` is only consulted when `caller` is
/// [`Caller::Assistant`] and is the string
/// [`crate::llm::ModelSettings::acknowledgement_name`] produces for
/// whatever is configured right now.
pub fn available_for(
    vault: &Vault,
    caller: Option<&Caller>,
    assistant_provider: Option<&str>,
) -> Vec<&'static Tool> {
    // Read once for the whole catalogue: whether this computer is still a
    // calendar new time can be put on. Off, `create_time_block` is not
    // offered, so a model asked for an appointment has only `create_event`,
    // and the default calendar, to reach for.
    let local = vault.this_computer_on();
    // And which apps the person switched off, whose tools are not offered at
    // all -- see [`Domain::app`].
    let off = vault.apps_off();
    all()
        .iter()
        .filter(|t| t.domain.available(vault))
        .filter(|t| t.domain.app().is_none_or(|app| !off.iter().any(|o| o == app)))
        .filter(|t| {
            t.domain != Domain::Mail || mail::offered_to(vault, t.name, caller, assistant_provider)
        })
        .filter(|t| local || t.name != time::CREATE_TIME_BLOCK)
        .collect()
}

/// Look a tool up by the name the model used.
pub fn find(name: &str) -> Option<&'static Tool> {
    all().iter().find(|t| t.name == name)
}

/// `text` on one line, whitespace runs folded to a space -- for a title, a
/// subject or a location on a confirmation card's first line, which is what
/// the chat panel and the Matrix question both treat as the card's own line,
/// everything after it being the long text below.
pub(crate) use crate::text::one_line;

/// Whether a `body` argument would throw away words that are already there:
/// what the record holds is not empty, and what it is to be given is not the
/// same -- including nothing at all.
///
/// What `update_note` and `update_entry` ask before they are called a loss.
/// Both take the whole body or none of it, so a call that sends one has no
/// "add to" reading: what was there is gone, with no undo. The new text is
/// folded through Markdown the way it will be stored before it is compared,
/// so sending back what was already written -- to change the title and
/// nothing else -- is not a replacement.
///
/// A blank body is a replacement here, because that is what it would be: the
/// two tools never get to ask, since [`Args::opt_str`] reads a blank string
/// as an omitted argument and the call then leaves the text alone. If that
/// ever changed, a blank body would be confirmed rather than wipe a record
/// as a plain write.
fn replaces_text(held_markdown: &str, new: &str) -> bool {
    let held = held_markdown.trim();
    if held.is_empty() {
        return false;
    }
    let new = new.trim();
    new.is_empty() || crate::richtext::RichDoc::from_markdown(new).to_markdown().trim() != held
}

/// The subject of the confirmation card for a call that [`replaces_text`]:
/// which record, and how much of it goes -- "the whole text, 340 words,
/// replaced by 12" is a question a person can answer, "update 0192f8b2-..." is
/// not.
fn replacement_subject(title: &str, held_markdown: &str, new: Option<&str>) -> String {
    let words = |text: &str| text.split_whitespace().count();
    match new {
        Some(new) => format!(
            "{title} \u{2014} its whole text ({} words) replaced by {} words",
            words(held_markdown),
            words(new)
        ),
        None => title.to_string(),
    }
}

/// `text` with every character nobody could see written out as `[U+XXXX]`,
/// for a confirmation card that shows words about to be sent or kept.
///
/// What is sent has them taken out ([`dispatch`] strips every write), but a
/// card that quietly leaves them out is not showing the person what the
/// model sent. The same rendering `jatayu_service::agent` gives the
/// cards it draws itself.
pub(crate) fn reveal_hidden(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if crate::hidden::is_hidden(c) {
            let _ = write!(out, "[U+{:04X}]", c as u32);
        } else {
            out.push(c);
        }
    }
    out
}

/// What a destructive call is about to act on, in the person's own words.
///
/// The confirmation gate exists so somebody can catch a misreading, and it
/// can only do that if it names the thing: "delete the deck" is a decision,
/// "delete 0192f8b2-…" is a coin toss. Every destructive tool takes an id
/// and nothing else, so the name has to be read out of the vault -- which
/// the tools themselves already do, just a moment too late to be asked
/// about.
///
/// `None` when there is nothing useful to say, which the interface draws as
/// a card with no subject rather than as an id nobody can check -- or when
/// `name` is not a tool, or is one with nothing to describe.
pub fn describe(ctx: &ToolContext<'_>, name: &str, arguments: &Value) -> Option<String> {
    let tool = find(name)?;
    let describe = tool.describe?;
    describe(ctx, &Args::new(tool.name, arguments))
}

/// What this particular call does, which is the tool's own [`Effect`]
/// unless [`Tool::outward_when`] says these arguments reach somebody
/// outside the vault -- in which case [`Effect::Outward`], whatever the tool
/// usually is. What every confirmation gate reads, rather than
/// [`Tool::effect`], so the card appears for exactly the calls that need
/// one. `None` when `name` is not a tool.
pub fn effect_for(ctx: &ToolContext<'_>, name: &str, arguments: &Value) -> Option<Effect> {
    let tool = find(name)?;
    let args = Args::new(tool.name, arguments);
    let reaches_people = tool.outward_when.is_some_and(|reaches| reaches(ctx, &args));
    let loses_something = tool.destructive_when.is_some_and(|loses| loses(ctx, &args));
    Some(if reaches_people {
        Effect::Outward
    } else if loses_something {
        Effect::Destructive
    } else {
        tool.effect
    })
}

/// Whether this call saves words a later turn reads as the person's wishes
/// or the assistant's instructions -- see [`Keeps`]. `false` for a tool that
/// is not in the catalogue, and for a read.
pub fn keeps(ctx: &ToolContext<'_>, name: &str, arguments: &Value) -> bool {
    let Some(tool) = find(name) else { return false };
    match tool.keeps {
        None | Some(Keeps::No) => false,
        Some(Keeps::Always) => true,
        Some(Keeps::When(steers)) => steers(ctx, &Args::new(tool.name, arguments)),
    }
}

/// Whether every call of this tool keeps, whatever its arguments: what an
/// MCP client is not even shown.
pub fn always_keeps(name: &str) -> bool {
    find(name).is_some_and(|t| matches!(t.keeps, Some(Keeps::Always)))
}

/// What this read brings into the turn -- see [`Hears`]. `None` for a tool
/// that is not in the catalogue, and for a write.
pub fn hears(name: &str) -> Option<Hears> {
    find(name).and_then(|t| t.hears)
}

/// Whether what this call deletes goes to Recently deleted -- see
/// [`Recoverable`]. `false` for a tool that is not in the catalogue.
pub fn recoverable(ctx: &ToolContext<'_>, name: &str, arguments: &Value) -> bool {
    let Some(tool) = find(name) else { return false };
    match tool.recoverable {
        Recoverable::No => false,
        Recoverable::Yes => true,
        Recoverable::When(can) => can(ctx, &Args::new(tool.name, arguments)),
    }
}

/// Every domain this tool's answer may carry -- see [`Tool::draws_from`].
/// Its own domain alone when it declares none.
pub fn draws_from(tool: &Tool) -> &'static [Domain] {
    if tool.draws_from.is_empty() {
        std::slice::from_ref(match tool.domain {
            Domain::Journals => &Domain::Journals,
            Domain::Notes => &Domain::Notes,
            Domain::Tasks => &Domain::Tasks,
            Domain::Calendars => &Domain::Calendars,
            Domain::Library => &Domain::Library,
            Domain::Trackers => &Domain::Trackers,
            Domain::Purpose => &Domain::Purpose,
            Domain::Routines => &Domain::Routines,
            Domain::Jobs => &Domain::Jobs,
            Domain::Agent => &Domain::Agent,
            Domain::Mail => &Domain::Mail,
            Domain::Meetings => &Domain::Meetings,
            Domain::News => &Domain::News,
            Domain::Money => &Domain::Money,
            Domain::ScreenTime => &Domain::ScreenTime,
            Domain::Files => &Domain::Files,
            Domain::Health => &Domain::Health,
        })
    } else {
        tool.draws_from
    }
}

/// Whether a caller withheld `withheld` may be offered `tool` at all: none of
/// the domains its answer draws on is withheld. See [`Tool::draws_from`].
pub fn offered_despite(tool: &Tool, withheld: &[Domain]) -> bool {
    !draws_from(tool).iter().any(|d| withheld.contains(d))
}

/// Whether an MCP client is refused this call: one of [`NOT_OVER_MCP`], or a
/// call that [keeps](Keeps) -- words read into the assistant's later turns
/// as the person's own, which an outside model must not be able to write.
pub fn refused_over_mcp(ctx: &ToolContext<'_>, name: &str, arguments: &Value) -> bool {
    is_not_over_mcp(name) || keeps(ctx, name, arguments)
}

/// Whether any string anywhere in `value` holds a [hidden](crate::hidden)
/// character.
fn value_has_hidden(value: &Value) -> bool {
    match value {
        Value::String(s) => s.chars().any(crate::hidden::is_hidden),
        Value::Array(items) => items.iter().any(value_has_hidden),
        Value::Object(map) => map.values().any(value_has_hidden),
        _ => false,
    }
}

/// `value` with every [hidden](crate::hidden) character taken out of every
/// string in it, keys included -- a key is as free for a model to write as a
/// value is.
fn value_without_hidden(value: &Value) -> Value {
    match value {
        Value::String(s) => Value::String(crate::hidden::strip_hidden(s).into_owned()),
        Value::Array(items) => Value::Array(items.iter().map(value_without_hidden).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| {
                    (crate::hidden::strip_hidden(k).into_owned(), value_without_hidden(v))
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Run one tool call.
///
/// Refuses a tool the vault cannot serve rather than failing somewhere
/// deeper with a message about storage backends, and refuses an unknown name
/// with the list of real ones — which is what a model that has invented a
/// tool needs in order to recover on the next turn.
///
/// While [`ToolContext::drafting`] is set, a call whose [`Effect`] is not
/// [`Effect::Read`] and whose name is not in [`Drafting::direct`] is turned
/// into a [`crate::proposal::Proposal`] instead of being run -- see
/// [`dispatch_drafting`] -- except for the two mail tools that write a
/// draft, which run for real and gain a second, linked proposal to send it.
/// See `agent::tools::mail`'s own module docs for why that pair is the one
/// documented exception rather than a rule this function has to guess at.
pub fn dispatch(ctx: &ToolContext<'_>, name: &str, arguments: &Value) -> Result<Value> {
    let tool = find(name).ok_or_else(|| {
        Error::Invalid(format!(
            "there is no tool called {name:?}. Available tools: {}",
            available(ctx.vault).iter().map(|t| t.name).collect::<Vec<_>>().join(", ")
        ))
    })?;

    if !tool.domain.available(ctx.vault) {
        return Err(Error::Unsupported("this vault's backend does not store that"));
    }
    // The second of the two places [`NOT_OVER_MCP`] is enforced: the MCP
    // server leaves these out of its list and refuses them by name, and this
    // is what stops one reached through any other door -- `run_tool` with
    // the claim of an MCP connection -- from running.
    if matches!(ctx.caller, Some(Caller::Mcp { .. })) && refused_over_mcp(ctx, tool.name, arguments)
    {
        return Err(Error::Invalid(not_over_mcp_message(tool.name)));
    }
    if tool.effect.is_write() && !ctx.vault.is_writable() {
        return Err(Error::Invalid(
            "this vault is open read-only, so nothing can be changed right now".into(),
        ));
    }

    // What a write is handed has its invisible characters taken out first. A
    // model that read a stranger's mail may copy words into a fact, a skill,
    // a routine or a task, and a line of zero-width or Unicode tag characters
    // is how an instruction rides along unseen by anybody who looks at the
    // saved record afterwards -- and is read as plain ASCII by some models
    // every time it is loaded back into a prompt. Taken out here, in the one
    // place every write passes, rather than in each tool's own parsing, so a
    // tool added next year is covered too. Reads keep what they were given:
    // a search for a string the person pasted should look for that string.
    let cleaned;
    let arguments = if tool.effect.is_write() && value_has_hidden(arguments) {
        cleaned = value_without_hidden(arguments);
        &cleaned
    } else {
        arguments
    };
    let args = Args::new(tool.name, arguments);

    if let Some(drafting) = &ctx.drafting
        && tool.effect != Effect::Read
        && !drafting.direct.contains(&tool.name)
        && !(drafting.moves_directly && tool.direct_when.is_some_and(|f| f(ctx, &args)))
    {
        if mail::writes_a_draft(tool.name) {
            return mail::run_drafting_write(ctx, tool, &args, drafting);
        }
        return dispatch_drafting(ctx, tool, &args, drafting);
    }

    (tool.run)(ctx, &args)
}

/// Records a change a tool just made on its own, so the person can see it
/// and undo it -- when there is nobody watching: in a dream or a daytime run
/// (`ctx.drafting` is set) or another unattended turn. In a conversation with
/// the person, where they asked for it and saw it done, nothing is recorded
/// and this returns `Ok(None)`.
///
/// Call it after the change is saved, with the records as they were before
/// and the ids of anything made: the vault reads each record's stamp itself.
/// The run and the `why` come from the call; `summary` is the line the person
/// reads ("Moved “Draft the plan” to Thursday").
pub(crate) fn log_change(
    ctx: &ToolContext<'_>,
    args: &Args<'_>,
    area: crate::agent::changes::ChangeArea,
    summary: String,
    before: Vec<crate::agent::changes::Before>,
    created: Vec<crate::agent::changes::RecordRef>,
) -> Result<Option<crate::agent::changes::Change>> {
    if ctx.drafting.is_none() && !ctx.unattended {
        return Ok(None);
    }
    let run_id = match ctx.drafting.as_ref().and_then(|d| d.source.as_ref()) {
        Some(crate::proposal::ProposalSource::Run { run_id }) => Some(*run_id),
        _ => None,
    };
    let why = args
        .opt_str(WHY_ARG)
        .map(|w| truncate_chars(w.trim(), crate::proposal::MAX_WHY_CHARS))
        .unwrap_or_default();
    let draft = crate::agent::changes::ChangeDraft {
        tool: args.tool().to_string(),
        area,
        summary,
        why,
        before,
        created,
    };
    ctx.vault.record_change(run_id, draft).map(Some)
}

/// The drafting half of [`dispatch`]: build the record this call would have
/// saved, and record it as a [`crate::proposal::Proposal`] instead of
/// saving it.
fn dispatch_drafting(
    ctx: &ToolContext<'_>,
    tool: &Tool,
    args: &Args<'_>,
    drafting: &Drafting,
) -> Result<Value> {
    let Some(build) = tool.build else {
        return Err(Error::Invalid(format!(
            "while dreaming you can only propose tasks, time on the calendar, memories, \
             routines, notes and skills, or write a mail draft; {:?} is not something you \
             can propose; mention it in your note instead.",
            tool.name
        )));
    };
    let built = build(ctx, args)?;
    propose(ctx, drafting, args, built)
}

/// Turn a [`Built`] call into a saved, pending [`crate::proposal::Proposal`],
/// after the two checks every proposal passes regardless of which tool made
/// it: the policy, and the run's own budget.
///
/// Shared with `agent::tools::mail::run_drafting_write`, which reaches this
/// after writing a real `Draft` -- the one call that both does something and
/// proposes something in the same turn.
fn propose(
    ctx: &ToolContext<'_>,
    drafting: &Drafting,
    args: &Args<'_>,
    built: Built,
) -> Result<Value> {
    check_policy(ctx, built.payload.kind())?;
    check_cap(ctx, drafting)?;

    let why =
        args.opt_str(WHY_ARG).map(|s| truncate_chars(s.trim(), crate::proposal::MAX_WHY_CHARS));
    finish_proposal(ctx, built, why, drafting.source)
}

/// Build the record `name`'s tool call would have saved, and record it as a
/// pending [`crate::proposal::Proposal`] made by `source`, instead of running
/// the call at all.
///
/// The entry point for parking a call that was never drafting in the first
/// place: the rail's "later" answer on a confirmation card, and an
/// unattended run's own park-instead-of-decline, both in
/// `jatayu_service::agent::ConfirmGate` -- see `docs/plans/dreaming.md`'s
/// Phase 5. Reuses the tool's own `build`, the same function
/// [`dispatch_drafting`] calls, so a parked call and a dreamed one are saved
/// through identical code; refuses outright, in words that can be repeated
/// back to the model or shown to a person, when the tool has no builder at
/// all -- `dispatch_drafting`'s own refusal, restated for a caller with no
/// [`Drafting`] to read it off.
///
/// Checks [`check_policy`] before saving. There is no run budget here:
/// [`check_cap`] is a dream's own per-run limit, and neither caller of this
/// function is one -- the vault's ceiling on pending proposals is
/// [`crate::vault::Vault::save_proposal`]'s to enforce regardless, exactly as
/// it already does for a dream.
pub fn propose_call(
    ctx: &ToolContext<'_>,
    name: &str,
    arguments: &Value,
    source: crate::proposal::ProposalSource,
) -> Result<Value> {
    let tool =
        find(name).ok_or_else(|| Error::Invalid(format!("there is no tool called {name:?}")))?;
    let Some(build) = tool.build else {
        return Err(Error::Invalid(format!(
            "{} cannot be saved for later; it has no proposal form",
            tool.name
        )));
    };
    let args = Args::new(tool.name, arguments);
    let built = build(ctx, &args)?;
    check_policy(ctx, built.payload.kind())?;
    finish_proposal(ctx, built, None, Some(source))
}

/// The part of [`propose`] and [`propose_call`] that is neither a policy nor
/// a budget: build the [`crate::proposal::Proposal`] itself and save it.
fn finish_proposal(
    ctx: &ToolContext<'_>,
    built: Built,
    why: Option<String>,
    source: Option<crate::proposal::ProposalSource>,
) -> Result<Value> {
    let now = jiff::Timestamp::now();
    let mut p = crate::proposal::Proposal::new(built.payload, built.caption, now, ctx.tz)
        .with_about(built.about);
    if let Some(why) = why {
        p = p.with_why(why);
    }
    if let Some(source) = source {
        p = p.made_by(source);
    }
    ctx.vault.save_proposal(&p)?;

    Ok(json!({
        "ok": true,
        "action": "proposed",
        "kind": p.kind.as_str(),
        "name": p.caption,
        "id": p.id.to_string(),
        "note": "Not done yet: the person will accept or decline it.",
    }))
}

/// Refuse up front when the vault's own ceiling on pending proposals has been
/// reached. [`crate::vault::Vault::save_proposal`] enforces the same
/// ceiling, but only at the end; a caller that writes something real
/// *before* it proposes -- `run_drafting_write` -- has to know first, or
/// every refused attempt leaves its real write behind.
fn check_pending_room(ctx: &ToolContext<'_>) -> Result<()> {
    let pending = ctx.vault.pending_proposals()?;
    if pending >= crate::proposal::MAX_PENDING_PROPOSALS {
        return Err(Error::Invalid(format!(
            "{pending} proposals are already waiting for an answer; make no more \
             until some are accepted or declined"
        )));
    }
    Ok(())
}

/// Refuse a kind of proposal the person has switched off, in words a model
/// can act on: not "forbidden", but which knob to stop reaching for.
fn check_policy(ctx: &ToolContext<'_>, kind: crate::proposal::ProposalKind) -> Result<()> {
    let settings = ctx.vault.agent_settings()?;
    if !settings.proposals.allows(kind) {
        return Err(Error::Invalid(format!(
            "the person has switched off proposals of {}",
            kind.as_str()
        )));
    }
    Ok(())
}

/// Refuse past a run's own budget on how many proposals it may make -- see
/// `crate::proposal::max_per_run`. `None` on either half of [`Drafting`]
/// means no cap beyond the vault's own on pending proposals, which
/// [`crate::vault::Vault::save_proposal`] already enforces.
fn check_cap(ctx: &ToolContext<'_>, drafting: &Drafting) -> Result<()> {
    let Some(max) = drafting.max_proposals else { return Ok(()) };
    let Some(crate::proposal::ProposalSource::Run { run_id }) = drafting.source else {
        return Ok(());
    };
    let made = ctx.vault.proposals(&crate::store::proposals::ProposalQuery {
        run_id: Some(run_id),
        ..Default::default()
    })?;
    if made.len() >= max {
        return Err(Error::Invalid(format!(
            "this run may make at most {max} proposals and has already made that many; \
             say what is left in your note instead"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`TryFrom<RecordKind> for Domain`] is an exhaustive match with no
    /// wildcard, so it cannot silently start skipping a variant; this pins
    /// what each group actually maps to, and that `Proposal` -- proposed
    /// work, not a domain of its own -- is the one kind refused.
    #[test]
    fn every_record_kind_maps_to_its_domain_or_is_refused() {
        for (kind, domain) in [
            (RecordKind::Journal, Domain::Journals),
            (RecordKind::Entry, Domain::Journals),
            (RecordKind::Note, Domain::Notes),
            (RecordKind::Project, Domain::Tasks),
            (RecordKind::Task, Domain::Tasks),
            (RecordKind::Block, Domain::Tasks),
            (RecordKind::Calendar, Domain::Calendars),
            (RecordKind::Event, Domain::Calendars),
            (RecordKind::Kind, Domain::Library),
            (RecordKind::Item, Domain::Library),
            (RecordKind::Log, Domain::Library),
            (RecordKind::Tracker, Domain::Trackers),
            (RecordKind::Reading, Domain::Trackers),
            (RecordKind::Area, Domain::Purpose),
            (RecordKind::Goal, Domain::Purpose),
            (RecordKind::Routine, Domain::Routines),
            (RecordKind::RoutineRun, Domain::Routines),
            (RecordKind::Job, Domain::Jobs),
            (RecordKind::Conversation, Domain::Agent),
            (RecordKind::Message, Domain::Agent),
            (RecordKind::Memory, Domain::Agent),
            (RecordKind::Account, Domain::Mail),
            (RecordKind::Mailbox, Domain::Mail),
            (RecordKind::MailMessage, Domain::Mail),
            (RecordKind::Thread, Domain::Mail),
            (RecordKind::Draft, Domain::Mail),
            (RecordKind::Op, Domain::Mail),
            (RecordKind::Recording, Domain::Meetings),
            (RecordKind::Transcript, Domain::Meetings),
            (RecordKind::Voiceprint, Domain::Meetings),
            (RecordKind::NewsSource, Domain::News),
            (RecordKind::Story, Domain::News),
            (RecordKind::BankLink, Domain::Money),
            (RecordKind::BankAccount, Domain::Money),
            (RecordKind::Txn, Domain::Money),
            (RecordKind::MoneyCategory, Domain::Money),
            (RecordKind::MoneyRule, Domain::Money),
            (RecordKind::ScreenApp, Domain::ScreenTime),
            (RecordKind::ScreenCategory, Domain::ScreenTime),
            (RecordKind::File, Domain::Files),
            (RecordKind::Album, Domain::Files),
            (RecordKind::HealthSource, Domain::Health),
            (RecordKind::Workout, Domain::Health),
            (RecordKind::Medication, Domain::Health),
            (RecordKind::Dose, Domain::Health),
            (RecordKind::Condition, Domain::Health),
            (RecordKind::LabResult, Domain::Health),
            (RecordKind::HealthDocument, Domain::Health),
            (RecordKind::Allergy, Domain::Health),
            (RecordKind::Food, Domain::Health),
            (RecordKind::Meal, Domain::Health),
        ] {
            assert_eq!(Domain::try_from(kind), Ok(domain), "{kind:?}");
        }
        assert_eq!(Domain::try_from(RecordKind::Proposal), Err(()));
    }

    /// The rule that has to hold before there is a domain it applies to.
    ///
    /// A tool from a secret domain must be absent from what the model is
    /// offered -- not present and refused, not present behind a confirmation.
    /// A model that is told a tool exists can be talked into calling it, and
    /// a refusal it can see is a refusal it can try to talk its way around.
    #[test]
    fn a_secret_domain_is_never_offered_to_a_model() {
        for tool in catalog() {
            if tool.domain.sensitivity() == Sensitivity::Secret {
                panic!(
                    "{} is in a secret domain and is in the catalogue; \
                     `available` filters it out, but nothing should be there to filter",
                    tool.name
                );
            }
        }
    }

    /// Every tool that deletes something can name what it is about to delete.
    ///
    /// The confirmation card is the whole of the protection here -- there is
    /// no undo in this application -- and a card with no subject on it asks
    /// somebody to approve the deletion of a record they cannot identify.
    /// `describe` is a field on the tool rather than a name-matched list
    /// beside the catalogue precisely so this cannot go quiet again: a
    /// destructive tool added without setting it fails this test rather
    /// than shipping a blank card.
    #[test]
    fn every_destructive_tool_can_name_what_it_would_delete() {
        for tool in catalog() {
            if tool.effect == Effect::Destructive {
                assert!(
                    tool.describe.is_some(),
                    "{} deletes something and has no describe fn, so its confirmation \
                     card would name nothing",
                    tool.name
                );
            }
        }
    }

    /// The sibling of the test above, for the fourth effect. `Effect::Outward`
    /// carries no undo stack either -- the confirmation card is the whole of
    /// the protection -- and a card that cannot say who a message is about to
    /// reach asks somebody to approve sending it blind.
    #[test]
    fn every_outward_tool_can_name_who_it_reaches() {
        for tool in catalog() {
            if tool.effect == Effect::Outward || tool.outward_when.is_some() {
                assert!(
                    tool.describe.is_some(),
                    "{} reaches somebody outside the vault and has no describe fn, so its \
                     confirmation card would name nobody",
                    tool.name
                );
            }
        }
    }

    /// The sibling of the two above, for a write that is only sometimes a
    /// loss. `update_note` that renames a note destroys nothing and is not
    /// confirmed; the same call that replaces the text is, and a card with no
    /// subject asks somebody to approve losing words they cannot identify.
    #[test]
    fn every_tool_that_can_lose_work_can_name_it() {
        for tool in catalog() {
            if tool.destructive_when.is_some() {
                assert!(
                    tool.describe.is_some(),
                    "{} can destroy what is there and has no describe fn, so its \
                     confirmation card would name nothing",
                    tool.name
                );
            }
        }
    }

    /// Whatever starts the assistant's own work, or changes what it keeps
    /// and is told, is kept from an MCP client. A tool added to those domains
    /// next year fails this rather than shipping reachable.
    #[test]
    fn nothing_that_makes_the_assistant_act_or_remember_is_left_to_mcp() {
        for name in NOT_OVER_MCP {
            let tool = find(name).unwrap_or_else(|| panic!("{name} is not a tool"));
            assert_ne!(tool.effect, Effect::Read, "{name} is a read, and an MCP client may read");
        }
        for tool in catalog() {
            let assistants_own =
                matches!(tool.domain, Domain::Routines | Domain::Jobs | Domain::Agent);
            if assistants_own && tool.effect != Effect::Read && tool.name != "cancel_job" {
                assert!(
                    is_not_over_mcp(tool.name),
                    "{} writes the assistant's own work or memory and an MCP client could run it",
                    tool.name
                );
            }
        }
    }

    /// Every write has said whether what it saves steers later turns, and no
    /// read pretends to. A tool added without the answer fails here rather
    /// than shipping past the chat gate's `keep` question and MCP's refusal.
    #[test]
    fn every_write_says_whether_it_keeps() {
        let unanswered: Vec<&str> = catalog()
            .iter()
            .filter(|t| (t.effect != Effect::Read) != t.keeps.is_some())
            .map(|t| t.name)
            .collect();
        assert!(
            unanswered.is_empty(),
            "a write must set `keeps` and a read must not: {unanswered:?}"
        );
    }

    /// Every read has said what it brings into the turn, and no write
    /// pretends to. A read of a stranger's words added without it would
    /// leave the turn believing it heard only the person.
    #[test]
    fn every_read_says_what_it_hears() {
        let unanswered: Vec<&str> = catalog()
            .iter()
            .filter(|t| (t.effect == Effect::Read) != t.hears.is_some())
            .map(|t| t.name)
            .collect();
        assert!(
            unanswered.is_empty(),
            "a read must set `hears` and a write must not: {unanswered:?}"
        );
    }

    /// Only a delete can be undone from Recently deleted.
    #[test]
    fn only_a_delete_is_recoverable() {
        for tool in catalog() {
            if !matches!(tool.recoverable, Recoverable::No) {
                assert_eq!(
                    tool.effect,
                    Effect::Destructive,
                    "{} says it is recoverable and does not delete",
                    tool.name
                );
            }
        }
    }

    /// The assistant's own reads -- memories, feedback, what it reached out
    /// about -- are written from every other domain, so each says which ones
    /// its answer may carry, and a caller withheld one is not offered it.
    #[test]
    fn every_read_of_the_assistants_own_says_what_it_draws_from() {
        let silent: Vec<&str> = catalog()
            .iter()
            .filter(|t| t.domain == Domain::Agent && t.effect == Effect::Read)
            .filter(|t| t.draws_from.is_empty())
            .map(|t| t.name)
            .collect();
        assert!(silent.is_empty(), "say what these draw from: {silent:?}");
    }

    /// What always keeps is refused to an MCP client, whatever its scopes.
    #[test]
    fn what_always_keeps_is_kept_from_mcp() {
        let dir = tempfile::tempdir().unwrap();
        let vault = crate::vault::Vault::create(
            dir.path(),
            crate::vault::VaultConfig {
                name: "Test".into(),
                backend: "memory".into(),
                password: None,
                ..Default::default()
            },
            crate::testing::registry(),
        )
        .unwrap();
        let ctx = ToolContext::new(&vault, Date::constant(2026, 9, 16), "UTC");
        for tool in catalog() {
            if matches!(tool.keeps, Some(Keeps::Always)) {
                assert!(
                    refused_over_mcp(&ctx, tool.name, &serde_json::json!({})),
                    "{} keeps, and an MCP client could call it",
                    tool.name
                );
            }
        }
    }

    #[test]
    fn only_other_words_written_over_words_that_are_there_are_a_replacement() {
        assert!(replaces_text("Cut the joists.", "Something else entirely"));
        // The same words sent back, or an edit that only carries a title, is
        // not a loss.
        assert!(!replaces_text("Cut the joists.", "Cut the joists."));
        assert!(!replaces_text("Cut the joists.", "  Cut the joists.\n"));
        // Nothing there to lose.
        assert!(!replaces_text("", "First words"));
        assert!(!replaces_text("  \n", "First words"));
        assert!(!replaces_text("", ""));
        // Words written over with nothing are the plainest loss of all.
        assert!(replaces_text("Cut the joists.", ""));
        assert!(replaces_text("Cut the joists.", "   "));
    }

    #[test]
    fn a_replacement_card_names_the_record_and_how_much_of_it_goes() {
        assert_eq!(
            replacement_subject("Deck", "one two three", Some("four five")),
            "Deck \u{2014} its whole text (3 words) replaced by 2 words"
        );
        assert_eq!(replacement_subject("Deck", "one two three", None), "Deck");
    }

    #[test]
    fn a_hidden_character_on_a_card_is_written_out_and_a_joiner_is_left_alone() {
        assert_eq!(reveal_hidden("a\u{200B}b\u{E0041}"), "a[U+200B]b[U+E0041]");
        assert_eq!(reveal_hidden("plain \u{200D} joiner kept"), "plain \u{200D} joiner kept");
    }

    /// Every domain has said which it is. The match in `sensitivity` is
    /// exhaustive, so this is really a check that the list below was updated
    /// when a variant was added -- which is the moment the decision is made.
    #[test]
    fn every_domain_has_answered_the_question() {
        for domain in Domain::ALL {
            assert_eq!(domain.sensitivity(), Sensitivity::Ordinary, "{domain:?}");
        }
    }

    #[test]
    fn every_tool_has_a_unique_name_and_a_usable_schema() {
        let mut seen = std::collections::BTreeSet::new();
        for tool in catalog() {
            assert!(seen.insert(tool.name), "two tools are called {:?}", tool.name);
            assert!(
                !tool.description.trim().is_empty(),
                "{} has no description, so no model can choose it",
                tool.name
            );

            let schema = tool.parameters();
            assert_eq!(schema["type"], "object", "{} has a non-object schema", tool.name);
            let props = schema["properties"].as_object().expect("properties");
            // Every required argument must actually be declared, or the
            // provider rejects the whole tool list and nothing works.
            for required in schema["required"].as_array().unwrap() {
                let key = required.as_str().unwrap();
                assert!(
                    props.contains_key(key),
                    "{}: `{key}` is required but not declared",
                    tool.name
                );
            }
            for (key, prop) in props {
                assert!(
                    prop.get("description").and_then(|d| d.as_str()).is_some_and(|d| !d.is_empty()),
                    "{}: `{key}` has no description",
                    tool.name
                );
            }
        }
    }

    /// The confirmation gate is only as good as this list. A tool that
    /// removes something and is not marked destructive is one the gate never
    /// sees.
    #[test]
    fn every_tool_that_deletes_says_so() {
        for tool in catalog() {
            let deletes = tool.name.starts_with("delete_")
                || tool.name == "forget"
                // A memory or a topic let go: kept 30 days for Undo, but not
                // in Recently deleted.
                || tool.name == "retire_memory"
                || tool.name == "remove_memory_topic"
                || tool.name == "unfollow_source"
                // Takes a file out of the folder it was in, which a sync
                // tool may carry to every other device before anybody
                // thinks to look in the trash.
                || tool.name == "trash_files";
            assert_eq!(
                deletes,
                tool.effect == Effect::Destructive,
                "{} is {:?} but its name says otherwise",
                tool.name,
                tool.effect
            );
        }
    }

    #[test]
    fn the_catalogue_covers_every_domain_the_vault_has() {
        for domain in Domain::ALL {
            assert!(
                catalog().iter().any(|t| t.domain == domain),
                "nothing in the catalogue serves {domain:?}"
            );
        }
    }

    #[test]
    fn an_unknown_tool_is_named_rather_than_shrugged_at() {
        assert!(find("add_task").is_none(), "the tool is called create_task");
        assert!(find("create_task").is_some());
    }

    // ---- argument parsing ------------------------------------------------

    fn args(v: Value) -> (&'static str, Value) {
        ("test_tool", v)
    }

    #[test]
    fn null_is_treated_as_absent() {
        // Models emit `null` constantly for optional arguments, and a
        // schema-correct `{"project_id": null}` means "no project".
        let (name, v) = args(json!({ "project_id": null, "title": "x" }));
        let a = Args::new(name, &v);
        assert!(a.opt_str("project_id").is_none());
        assert_eq!(a.str("title").unwrap(), "x");
        assert!(a.opt_id::<crate::id::ProjectId>("project_id", "project").unwrap().is_none());
    }

    #[test]
    fn a_number_sent_as_a_string_is_still_a_number() {
        let (name, v) = args(json!({ "estimate_minutes": "30", "limit": 10, "value": "2.5" }));
        let a = Args::new(name, &v);
        assert_eq!(a.opt_u32("estimate_minutes"), Some(30));
        assert_eq!(a.limit(), 10);
        assert_eq!(a.opt_f64("value"), Some(2.5));
    }

    #[test]
    fn the_result_limit_is_clamped_at_both_ends() {
        let (name, v) = args(json!({}));
        assert_eq!(Args::new(name, &v).limit(), DEFAULT_LIMIT, "an unasked limit has a default");

        let (name, v) = args(json!({ "limit": 100_000 }));
        assert_eq!(Args::new(name, &v).limit(), MAX_LIMIT, "a huge ask is capped, not honoured");

        let (name, v) = args(json!({ "limit": 0 }));
        assert_eq!(Args::new(name, &v).limit(), 1, "zero rows is never what was meant");
    }

    #[test]
    fn a_single_string_where_a_list_was_asked_for_is_understood() {
        let (name, v) = args(json!({ "tags": "work, urgent" }));
        assert_eq!(Args::new(name, &v).strings("tags"), vec!["work", "urgent"]);

        let (name, v) = args(json!({ "tags": ["work", "  ", "urgent"] }));
        assert_eq!(Args::new(name, &v).strings("tags"), vec!["work", "urgent"]);

        let (name, v) = args(json!({}));
        assert!(Args::new(name, &v).strings("tags").is_empty());
    }

    #[test]
    fn a_relative_date_is_refused_with_advice_rather_than_a_serde_error() {
        // The error is a prompt: it is sent back to the model, which then
        // gets one more turn to be right.
        let (name, v) = args(json!({ "due_date": "next friday" }));
        let err = Args::new(name, &v).opt_date("due_date").unwrap_err().to_string();
        assert!(err.contains("2026-09-14"), "should show the format: {err}");
        assert!(err.contains("next friday"), "should quote what it got: {err}");
        assert!(err.contains("test_tool"), "should name the tool: {err}");
    }

    #[test]
    fn a_bad_id_says_which_kind_was_wanted_and_how_to_get_one() {
        let (name, v) = args(json!({ "task_id": "the deck one" }));
        let err =
            Args::new(name, &v).id::<crate::id::TaskId>("task_id", "task").unwrap_err().to_string();
        assert!(err.contains("task id"), "got {err}");
        assert!(err.contains("List or search"), "should say how to recover: {err}");
    }

    #[test]
    fn an_enum_is_case_insensitive_and_lists_its_alternatives() {
        let (name, v) = args(json!({ "status": "Done" }));
        let parsed: crate::task::TaskStatus =
            Args::new(name, &v).opt_enum("status", tasks::STATUSES).unwrap().unwrap();
        assert_eq!(parsed, crate::task::TaskStatus::Done);

        let (name, v) = args(json!({ "status": "finished" }));
        let err = Args::new(name, &v)
            .opt_enum::<crate::task::TaskStatus>("status", tasks::STATUSES)
            .unwrap_err()
            .to_string();
        assert!(err.contains("backlog, todo"), "should list what is allowed: {err}");
    }

    #[test]
    fn a_missing_required_argument_names_itself() {
        let (name, v) = args(json!({}));
        let err = Args::new(name, &v).str("title").unwrap_err().to_string();
        assert!(err.contains("`title` is required"), "got {err}");
    }

    // ---- drafting ---------------------------------------------------------

    /// While drafting, a model must be able to say *why* it is proposing a
    /// write -- but there is nothing to explain about a call that changes
    /// nothing, so a read tool's schema is left exactly as it is.
    #[test]
    fn a_write_tools_schema_gains_why_while_drafting_and_a_read_tools_does_not() {
        let create_task = find("create_task").expect("create_task is in the catalogue");
        let plain = create_task.parameters();
        assert!(
            plain["properties"].get(WHY_ARG).is_none(),
            "the ordinary schema should not carry it"
        );
        let drafting = create_task.parameters_for(true);
        assert!(drafting["properties"].get(WHY_ARG).is_some(), "{drafting}");
        assert!(!drafting["required"].as_array().unwrap().iter().any(|v| v == WHY_ARG), "optional");

        // `parameters_for(false)` is exactly `parameters()` -- no `why`
        // appears just because a caller asked the drafting question.
        assert_eq!(create_task.parameters_for(false), plain);

        let list_tasks = find("list_tasks").expect("list_tasks is in the catalogue");
        assert_eq!(list_tasks.effect, Effect::Read);
        assert_eq!(
            list_tasks.parameters_for(true),
            list_tasks.parameters(),
            "a read tool gains nothing while drafting"
        );
    }

    // ---- propose_call -------------------------------------------------
    //
    // The building-and-saving half of this is exercised end to end against a
    // real backend in `crates/jatayu-vault/tests/propose_call.rs` -- the
    // in-memory store this crate tests against on its own holds no proposals
    // at all (see `crate::testing::MemStore`, deliberately minimal so
    // `the_assistant_is_offered_only_the_tools_the_backend_can_serve` has a
    // backend poorer than the others to test against). What is worth a test
    // here, with no vault write involved, is the refusal: a tool with no
    // `build` is turned away before anything is touched.

    #[test]
    fn propose_call_refuses_a_tool_with_no_builder_before_touching_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let v = crate::vault::Vault::create(
            dir.path(),
            crate::vault::VaultConfig {
                name: "Test".into(),
                backend: "memory".into(),
                password: None,
                ..Default::default()
            },
            crate::testing::registry(),
        )
        .unwrap();
        let ctx = ToolContext {
            vault: &v,
            today: Date::constant(2026, 9, 16),
            tz: "UTC",
            conversation: None,
            unattended: false,
            follow_up: false,
            caller: None,
            withheld: &[],
            mail_search: None,
            documents: None,
            assistant_provider: None,
            mail_rate_limit: None,
            after_mail_write: None,
            invite_responder: None,
            calendar_writer: None,
            drafting: None,
        };
        // `delete_entry` is a `Destructive` tool with no `build` -- see
        // `agent::tools::journals`, where nothing is ever proposable.
        let err = propose_call(
            &ctx,
            "delete_entry",
            &json!({ "entry_id": "not-a-real-id" }),
            crate::proposal::ProposalSource::Run { run_id: crate::id::RoutineRunId::new() },
        )
        .expect_err("a journal entry has no proposal form");
        assert!(err.to_string().contains("no proposal form"), "got {err}");
    }
}
