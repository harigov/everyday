//! Who is calling, and what they are allowed to ask for.
//!
//! Every command runs against a [`Ctx`]. On the desktop, with a vault open in
//! this process, that context is [`Ctx::local`] and holds every scope -- the
//! window in front of you is the vault's owner and there is nothing to
//! restrict. It exists anyway, and it exists *now*, because of what is coming
//! rather than what is here.
//!
//! # Why scopes are on the wire before anything checks them
//!
//! A paired device holds a token, and the first release issues one scope to
//! every token: [`Scope::All`]. That is the honest answer for a journal, a
//! todo list and a shelf of books, where a client either has the vault or
//! does not.
//!
//! It stops being the honest answer the moment this application grows a
//! passwords app, and the weakest client it will ever have is a browser
//! extension -- extension storage is readable by anything holding the
//! profile, and a content script lives inside pages nobody here controls.
//! Retrofitting scopes at that point means invalidating every token and
//! asking every device to pair again, which is the sort of upgrade people
//! remember. So the pairing exchange carries a scope list from the first
//! release, and each command says which scope it needs.
//!
//! # Step-up, likewise
//!
//! [`Ctx::proved_at`] records when this caller last demonstrated the vault
//! password. Nothing consults it yet. A command marked
//! [`sensitive`](crate::command::Command::sensitive) -- revealing a stored
//! password, exporting a vault -- is where it will be consulted, and the
//! field is here so that the day it is, no client needs a new protocol.

use crate::error::{CommandError, CommandResult, codes};
use serde::{Deserialize, Serialize};

/// How long a paired desktop's password proof lets it make owner-only edits
/// that move a secret -- see [`Ctx::require_trusted`].
pub const PROOF_WINDOW: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// What a caller is allowed to reach.
///
/// One per domain, plus three that are not domains: [`Scope::All`], which
/// every token gets today, [`Scope::Admin`], for the commands that configure
/// the server itself rather than touch the vault, and [`Scope::Any`], which is
/// required by one command and granted to nobody.
///
/// The two that do not exist yet -- `Contacts`, `Passwords` -- are absent on
/// purpose. A scope is added with the domain it guards, in the same change,
/// so there is never a window in which a command is reachable under a scope
/// nobody has thought about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    /// Everything. What a paired desktop client is issued today.
    All,
    Journals,
    /// Notes. Its own scope rather than a corner of `Journals`, because the
    /// two records answer different questions and a client may well want one
    /// without the other -- a browser extension that clips a page into a note
    /// has no business reading anybody's diary.
    Notes,
    /// Templates: the shapes a journal entry, a note or a meeting's notes
    /// start from.
    ///
    /// Its own scope rather than a corner of `Journals`, `Notes` or
    /// `Meetings`, because one template serves all three: a client that
    /// edits the list has no business reading any of them for it. Starting
    /// an entry or a note from a template does not need it -- `new_entry`
    /// and `new_note` fill their own in.
    Templates,
    Tasks,
    Calendars,
    Library,
    Trackers,
    /// Areas, goals, and the reports drawn against them.
    ///
    /// Its own scope rather than a corner of another, because a purpose is a
    /// pointer on almost every record in the vault: a client that can read
    /// areas and goals can read the *shape* of somebody's life -- which areas
    /// exist, how much time each takes -- without reading a single entry.
    Purpose,
    /// Accounts: the mailbox providers this vault has been signed in to.
    ///
    /// Its own scope rather than a corner of `Journals`, for a reason
    /// stronger than most of the others here: an account's own record is not
    /// sensitive, but the account is the credential mail and the calendar
    /// both borrow, and a client that could list or edit accounts could
    /// switch on an external agent's send access for a mailbox it does not
    /// otherwise touch. Never granted to the mail or calendar tool
    /// catalogues themselves -- those read `assistant_access` and
    /// `mcp_access` off the account they are already scoped to, not this.
    Accounts,
    /// Mail: mailboxes, threads and the messages in them.
    ///
    /// Its own scope, not a corner of `Journals`: mail is the one domain
    /// whose contents are written by strangers, and a client that could
    /// read it has no business inheriting that from a broader grant it
    /// asked for a diary. Never what the assistant's or MCP's mail tools
    /// check -- phase 5 reads `assistant_access` and `mcp_access` off the
    /// account a call already names, not this.
    Mail,
    Agent,
    /// Spending the quick model: the small extractions in
    /// [`jatayu_core::quick`].
    ///
    /// Its own scope rather than a corner of [`Scope::Agent`], for the same
    /// reason [`Scope::Web`] is its own: it is a capability that costs money
    /// and puts a request on a network, and it is deliberately not gated on
    /// the assistant being switched on. A client granted `Agent` can read
    /// somebody's threads; that is no reason for it to be able to spend their
    /// tokens filling in a shelf.
    Quick,
    /// Meeting notes: recordings, transcripts, voiceprints, and the
    /// settings that decide what gets recorded.
    ///
    /// Its own scope rather than a corner of [`Scope::Notes`]: a transcript
    /// is every word several people said, a voiceprint is biometric data,
    /// and starting a recording switches on somebody's microphone. A client
    /// that clips pages into notes has no business near any of it.
    Meetings,
    /// The Feed: the sources somebody follows and the stories they brought.
    ///
    /// Its own scope rather than a corner of [`Scope::Library`]: what a
    /// person follows is a fair picture of what they think about, and a
    /// client that reads a reading list has no business inheriting it.
    /// Fetching news puts requests on the network, but only to addresses the
    /// person chose, so it does not need [`Scope::Web`] as well.
    News,
    /// Money: linked banks, accounts, transactions, categories, budgets, and
    /// the Plaid keys that link them.
    ///
    /// Its own scope, never a corner of another: what somebody earns and
    /// spends is as private as anything in the vault, and a client that may
    /// read a calendar or a reading list has no business inheriting it.
    /// Holding it lets a client *set* the Plaid keys and connect a bank;
    /// nothing under it, or any other scope, hands a key or a bank token
    /// back out.
    Money,
    /// Screen time: the reports, the labels and categories, the settings,
    /// and forgetting what was recorded.
    ///
    /// Its own scope, never a corner of another: which apps and sites
    /// somebody spends their day on is a browsing history, and a client that
    /// may read a reading list has no business inheriting it.
    ScreenTime,
    /// Files: the catalog, the files folder, albums, uploads, and the
    /// settings that decide where the folder is.
    ///
    /// Its own scope, never a corner of another: what somebody keeps in
    /// their files -- documents, photographs of everyone they know -- is as
    /// private as anything in the vault, and a client that may read a
    /// reading list has no business inheriting it.
    Files,
    /// Sending heartbeats and nothing else: what a collector -- the browser
    /// extension, the GNOME Shell extension, another machine's shell -- is
    /// issued.
    ///
    /// Write-only on purpose. A token that leaks from a browser profile can
    /// add made-up usage and read nothing; [`Scope::ScreenTime`] does not
    /// imply it is needed, and holding it does not imply `ScreenTime`.
    Heartbeats,
    /// Health: samples, workouts, medications and doses, conditions, labs,
    /// documents, meals, the settings and the food-lookup keys.
    ///
    /// Its own scope, never a corner of another: somebody's body, medicines
    /// and diagnoses are as private as anything in the vault, and a client
    /// that may read a calendar has no business inheriting them.
    Health,
    /// Pushing health samples and nothing else: what the phone's Health
    /// Auto Export automation is issued (`record_health_push`), and what
    /// this app's own phone build sends its HealthKit or Health Connect
    /// reading under (`record_phone_health`; a paired phone holds it as
    /// part of `All`).
    ///
    /// Write-only, for [`Scope::Heartbeats`]' reason: the token sits in an
    /// app on a phone, and one that leaks can add made-up readings and read
    /// nothing. [`Scope::Health`] does not imply it, nor it `Health`.
    HealthIngest,
    /// Saving a link to the Library and a web page as a note, and nothing
    /// else: what the browser extension is issued when its owner lets it
    /// clip (`clip_link`, `clip_page`).
    ///
    /// Write-only, for [`Scope::Heartbeats`]' reason: the token sits in a
    /// browser profile, and one that leaks can add a link or a note and read
    /// nothing -- not the shelf it adds to, not the note it made.
    /// [`Scope::Library`] and [`Scope::Notes`] do not imply it is needed,
    /// and holding it implies neither.
    Clip,
    /// Asking the assistant a question that it answers by reading and only
    /// reading: what the browser extension is issued when its owner turns
    /// on the assistant in the browser.
    ///
    /// Not a corner of [`Scope::Agent`]: a caller holding only this may
    /// call `send_message` and nothing else of the assistant's, and every
    /// turn it starts is read-only whatever it asks for -- no tool that
    /// changes anything or reaches past the vault, and none of the private
    /// domains (see `Service::send_message`). It reads nothing directly:
    /// no conversation list, no memories, no settings, no event stream.
    Ask,
    /// Searching the web and fetching a picture. Its own scope because it is
    /// the one capability that puts a request on the network, and a client
    /// that only wants to read a shelf has no business asking for it.
    Web,
    /// Sharing, pairing, revoking a device. Never granted to a paired client:
    /// a device that could pair another device would make revocation a
    /// suggestion rather than a fact.
    Admin,
    /// Some scope, any scope -- a caller who is somebody rather than nobody.
    ///
    /// The one scope that is *required* and never *granted*, which is why it
    /// is absent from [`Scope::ALL`] and therefore unreachable through
    /// [`Scope::parse`]: no wire can ask for it and no token can carry it.
    ///
    /// It exists for `run_tool`, and for anything later that is shaped the
    /// same way. That command's declared scope cannot be honest, because what
    /// a call actually needs depends on *which tool it names* -- `add_task`
    /// wants `Tasks` and `delete_note` wants `Notes` -- and one field on one
    /// row cannot say so. Declaring `All` there meant the narrow tokens this
    /// exists to support could not call it at all; declaring any single domain
    /// meant refusing every caller who did not happen to hold that one.
    ///
    /// So the row asks only that the caller be authenticated, and the handler
    /// does the real check against the tool's own domain. That is a weaker
    /// table-level promise than every other row makes, and it is only sound
    /// because the handler's check is not optional -- see
    /// `domains::meta::run_tool`, where it is the first thing that happens.
    Any,
}

impl Scope {
    /// Whether a caller granted `scopes` holds this one: granted it by name,
    /// or granted [`Scope::All`]. [`Ctx::holds`]'s rule, for code that has
    /// only the list -- an event stream deciding what to pass on.
    pub fn granted_by(self, scopes: &[Scope]) -> bool {
        // `Any` asks a different question from every other scope: not "were
        // you granted this" but "were you granted anything". A caller with an
        // empty scope list is nobody, and must not slip through a check that
        // was written to mean "somebody".
        if self == Scope::Any {
            return !scopes.is_empty();
        }
        // `Admin` configures the server itself -- who is on it, what it
        // shares, where its backups go -- and is never implied by `All`,
        // which is everything in *one person's* vault. On a server with
        // several people, every one of them holds `All` over their own.
        if self == Scope::Admin {
            return scopes.contains(&Scope::Admin);
        }
        scopes.iter().any(|s| *s == Scope::All || *s == self)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Scope::All => "all",
            Scope::Journals => "journals",
            Scope::Notes => "notes",
            Scope::Templates => "templates",
            Scope::Tasks => "tasks",
            Scope::Calendars => "calendars",
            Scope::Library => "library",
            Scope::Trackers => "trackers",
            Scope::Purpose => "purpose",
            Scope::Accounts => "accounts",
            Scope::Mail => "mail",
            Scope::Agent => "agent",
            Scope::Quick => "quick",
            Scope::Meetings => "meetings",
            Scope::News => "news",
            Scope::Money => "money",
            Scope::ScreenTime => "screentime",
            Scope::Files => "files",
            Scope::Heartbeats => "heartbeats",
            Scope::Health => "health",
            Scope::HealthIngest => "healthIngest",
            Scope::Clip => "clip",
            Scope::Ask => "ask",
            Scope::Web => "web",
            Scope::Admin => "admin",
            Scope::Any => "any",
        }
    }

    /// Every scope a token may be issued, `All` included. `Admin` is in the
    /// list because the local window holds it; nothing issues it over a wire.
    /// `Any` is deliberately absent: it is a requirement, never a grant, and
    /// its absence here is what makes it unaskable through [`Scope::parse`].
    pub const ALL: &'static [Scope] = &[
        Scope::All,
        Scope::Journals,
        Scope::Notes,
        Scope::Templates,
        Scope::Tasks,
        Scope::Calendars,
        Scope::Library,
        Scope::Trackers,
        Scope::Purpose,
        Scope::Accounts,
        Scope::Mail,
        Scope::Agent,
        Scope::Quick,
        Scope::Meetings,
        Scope::News,
        Scope::Money,
        Scope::ScreenTime,
        Scope::Files,
        Scope::Heartbeats,
        Scope::Health,
        Scope::HealthIngest,
        Scope::Clip,
        Scope::Ask,
        Scope::Web,
        Scope::Admin,
    ];

    pub fn parse(s: &str) -> Option<Scope> {
        Scope::ALL.iter().copied().find(|scope| scope.as_str() == s)
    }
}

/// Where a call came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// The window in this process, or the process itself.
    Local,
    /// One more window of the desktop app in this process -- a single app
    /// opened on its own beside the main window -- by the origin its
    /// changes are stamped with: `window:` and the window's label.
    ///
    /// Everything [`Caller::Local`] may do; a caller of its own only so its
    /// writes are not stamped `local`. The main window drops changes with
    /// that origin as its own, so a task added in a window of its own would
    /// otherwise never reach the main window's list -- and that window, for
    /// its part, has to drop its own writes and not the main window's.
    Window(String),
    /// A process belonging to the same user, over the local socket. The
    /// operating system vouched for it, so there is no token.
    Socket,
    /// A paired device, by the id it was given at pairing time.
    Device(String),
    /// A paired copy of the desktop app that its owner paired *as a desk*,
    /// by its device id: the person is sitting at it.
    ///
    /// Decided by the owner when the pairing code was minted on the machine
    /// holding the vault -- never by anything the device sends -- and never
    /// an MCP token or a browser. It counts as present ([`Ctx::is_present`]):
    /// it gets the assistant's desk actions through its own desk channel and
    /// may make the owner-only edits that `Local` may, with a fresh password
    /// proof for the ones that move a secret ([`Ctx::require_trusted`]). It is
    /// *not* local ([`Ctx::is_local`]): a path it names is a path on another
    /// computer, so reading host paths and spawning host programs stay with
    /// this process's own windows.
    Desktop(String),
    /// The assistant, running a routine nobody asked for just now, named by
    /// the run it is doing.
    ///
    /// A caller of its own rather than [`Caller::Local`], for two reasons
    /// that both bite immediately. A window drops change events carrying its
    /// own origin, so that saving an entry does not reload the list it was
    /// saved in -- and a routine stamped `local` would therefore write a task
    /// that the window in the same process refused to draw. And the moment a
    /// vault gives up its key is measured from the last time a *person* used
    /// it, which is a question only something that knows who is asking can
    /// answer.
    Assistant(String),
}

impl Caller {
    /// The identity a change event is stamped with, so a client is not told
    /// about a write it made itself.
    pub fn origin(&self) -> Option<&str> {
        match self {
            Caller::Local => Some("local"),
            Caller::Window(origin) => Some(origin.as_str()),
            Caller::Socket => Some("socket"),
            Caller::Device(id) => Some(id.as_str()),
            Caller::Desktop(id) => Some(id.as_str()),
            Caller::Assistant(_) => Some("assistant"),
        }
    }

    /// The paired device's id, for a [`Caller::Device`] or a
    /// [`Caller::Desktop`]: the registry row to check when it is revoked.
    pub fn device_id(&self) -> Option<&str> {
        match self {
            Caller::Device(id) | Caller::Desktop(id) => Some(id.as_str()),
            _ => None,
        }
    }

    /// The run this call belongs to, if it is the assistant's.
    pub fn run(&self) -> Option<&str> {
        match self {
            Caller::Assistant(run) => Some(run.as_str()),
            _ => None,
        }
    }
}

/// Everything about one call that is not its arguments.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub caller: Caller,
    pub scopes: Vec<Scope>,
    /// When this caller last proved the vault password, if it ever did.
    /// Consulted by step-up, which does not exist yet. See the module docs.
    pub proved_at: Option<jiff::Timestamp>,
    /// The caller's own id for a write, so a retry that reaches a server
    /// which already applied it is answered from the record rather than
    /// applied twice. See [`crate::idempotency`].
    pub request_id: Option<String>,
    /// Which window of the calling device made this call -- `"local"` for
    /// its main window, `"window:app-todo"` for an app's own window -- as the
    /// device named it. Set only by the server's authentication, only for a
    /// [`Caller::Device`] or [`Caller::Desktop`], and only ever an origin
    /// suffix (see [`Ctx::origin`]): it never changes who the caller is or
    /// what it may reach.
    pub window: Option<String>,
    /// Whose vault this call is for, on a server holding several people's.
    /// `None` on a personal installation. Set by the server's authentication
    /// from the device row, and checked against the service the call reaches
    /// -- see `Service::call`.
    pub user: Option<jatayu_core::id::UserId>,
}

impl Ctx {
    /// The window in this process: everything, no request ids needed.
    pub fn local() -> Self {
        // `Admin` named beside `All`, which no longer implies it: the window
        // in this process is the machine's own, and configures it.
        Self {
            caller: Caller::Local,
            scopes: vec![Scope::All, Scope::Admin],
            proved_at: None,
            request_id: None,
            window: None,
            user: None,
        }
    }

    /// Another window in this process, named by its label: everything, as
    /// [`Ctx::local`], with an origin of its own. See [`Caller::Window`].
    pub fn window(label: &str) -> Self {
        Self { caller: Caller::Window(format!("window:{label}")), ..Self::local() }
    }

    pub fn with_request_id(mut self, id: Option<String>) -> Self {
        self.request_id = id;
        self
    }

    pub fn holds(&self, scope: Scope) -> bool {
        scope.granted_by(&self.scopes)
    }

    /// Whether this call comes from the desktop app's own window on the
    /// computer holding the vault -- not a paired device, a browser session,
    /// the local socket or the assistant. What may pick a folder or a file by
    /// path, set up a program to run, or point an account at another server:
    /// from anywhere else each of those would reach this computer's files,
    /// its programs, or the stored passwords.
    pub fn is_local(&self) -> bool {
        matches!(self.caller, Caller::Local | Caller::Window(_))
    }

    /// The person is at a desk: this process's own windows, or a paired
    /// desktop ([`Caller::Desktop`]). Not the local socket, not a phone or a
    /// browser, never the assistant. What the desk actions and the
    /// "only somebody sitting here" decisions ask -- as opposed to
    /// [`Ctx::is_local`], which guards host paths and host programs.
    pub fn is_present(&self) -> bool {
        matches!(self.caller, Caller::Local | Caller::Window(_) | Caller::Desktop(_))
    }

    /// The vault's operator: somebody present ([`Ctx::is_present`]), or a
    /// process of the same OS user over the local socket (the headless
    /// command line). For owner-only trust edits.
    pub fn is_operator(&self) -> bool {
        self.is_present() || matches!(self.caller, Caller::Socket)
    }

    /// Whether this caller proved the vault password within `within` of
    /// `now`.
    pub fn fresh_proof(&self, within: std::time::Duration, now: jiff::Timestamp) -> bool {
        let Some(at) = self.proved_at else { return false };
        let Ok(within) = jiff::SignedDuration::try_from(within) else { return false };
        now.duration_since(at) <= within && at <= now
    }

    /// For an owner-only edit that moves a secret or a trust decision: this
    /// process's windows and the local socket pass; a paired desktop passes
    /// only with a password proof from the last [`PROOF_WINDOW`]; anybody
    /// else is refused.
    pub fn require_trusted(&self, now: jiff::Timestamp) -> CommandResult<()> {
        match &self.caller {
            Caller::Local | Caller::Window(_) | Caller::Socket => Ok(()),
            Caller::Desktop(_) if self.fresh_proof(PROOF_WINDOW, now) => Ok(()),
            Caller::Desktop(_) => Err(CommandError::new(
                codes::PROOF_NEEDED,
                "enter your password again to change this from another computer",
            )),
            _ => Err(CommandError::new(
                codes::FORBIDDEN,
                "this can only be changed at a computer of your own",
            )),
        }
    }

    /// For a change to where data or a stored secret goes -- a model's
    /// address, a backup's destination, a connection's host, the server an
    /// account signs in to. Whoever can change the address can read what is
    /// sent there, so only the owner at a computer of their own: this
    /// process's windows pass; a present paired desktop passes once it has
    /// shown the vault password again ([`Ctx::require_trusted`], else
    /// `proof_needed`); a phone, a browser session, the socket and the
    /// assistant are refused.
    pub fn require_owner_for_destination(&self, now: jiff::Timestamp) -> CommandResult<()> {
        if self.is_local() {
            Ok(())
        } else if self.is_present() {
            self.require_trusted(now)
        } else {
            Err(CommandError::new(
                codes::FORBIDDEN,
                "where data is sent can be changed only from a computer of your own: from \
                 anywhere else it could be pointed at whatever address was typed. Change it there",
            ))
        }
    }

    /// What a change this call makes is stamped with: the caller's origin,
    /// and for a paired device that named the window it called from,
    /// `"{device}#{window}"` -- so the device's other windows hear the change
    /// while the window that made it does not. Exactly
    /// [`Caller::origin`] for every other caller and whenever no window was
    /// named.
    pub fn origin(&self) -> Option<String> {
        let base = self.caller.origin()?;
        match (&self.caller, &self.window) {
            (Caller::Device(_) | Caller::Desktop(_), Some(window)) => {
                Some(format!("{base}#{window}"))
            }
            _ => Some(base.to_string()),
        }
    }

    /// This context, naming the calling device's window.
    pub fn with_window(mut self, window: Option<String>) -> Self {
        self.window = window;
        self
    }

    /// Was `scope` granted *by name* -- not merely covered by [`Scope::All`]?
    ///
    /// For the one place a broad grant should not be enough: somebody
    /// else's model reaching Money over MCP. An MCP token is issued with
    /// `All` unless its owner narrows it, and most were issued before Money
    /// existed; a token minted to let a coding agent file tasks must not
    /// wake up one release later able to read every bank transaction. So
    /// `jatayu-server::mcp` offers money tools only to a token that names
    /// `money` itself. The window, the CLI and a paired copy of this
    /// application are the owner's own and keep `All`'s meaning.
    pub fn names(&self, scope: Scope) -> bool {
        self.scopes.contains(&scope)
    }

    pub fn require(&self, scope: Scope) -> CommandResult<()> {
        if self.holds(scope) {
            Ok(())
        } else {
            Err(CommandError::new(
                codes::FORBIDDEN,
                format!("this connection is not allowed to reach {}", scope.as_str()),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_is_a_superset_and_a_named_scope_is_not() {
        let everything = Ctx::local();
        assert!(everything.holds(Scope::Journals));
        assert!(everything.holds(Scope::Admin));

        let reader = Ctx { scopes: vec![Scope::Library], ..Ctx::local() };
        assert!(reader.holds(Scope::Library));
        assert!(!reader.holds(Scope::Journals));
        assert_eq!(reader.require(Scope::Journals).unwrap_err().code, "forbidden");
    }

    #[test]
    fn all_covers_money_but_does_not_name_it() {
        let everything = Ctx::local();
        assert!(everything.holds(Scope::Money));
        assert!(!everything.names(Scope::Money));
        let named = Ctx { scopes: vec![Scope::Tasks, Scope::Money], ..Ctx::local() };
        assert!(named.names(Scope::Money));
    }

    #[test]
    fn another_window_holds_everything_under_an_origin_of_its_own() {
        let window = Ctx::window("app-todo");
        assert!(window.holds(Scope::Admin));
        assert_eq!(window.caller.origin(), Some("window:app-todo"));
        // Not the main window's: that one drops `local` as its own write.
        assert_ne!(window.caller.origin(), Ctx::local().caller.origin());
    }

    #[test]
    fn every_scope_round_trips_through_its_spelling() {
        for scope in Scope::ALL {
            assert_eq!(Scope::parse(scope.as_str()), Some(*scope));
        }
        assert_eq!(Scope::parse("passwords"), None);
    }
}
