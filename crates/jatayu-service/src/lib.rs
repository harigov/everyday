//! Everything a client can ask a vault to do, with no window in sight.
//!
//! This crate is the middle of the application. Below it, [`jatayu_core`]
//! knows about journals, encryption and storage and has no async runtime, no
//! TLS stack and no way to open a socket. Above it sit the things that own a
//! process: the desktop shell, the `serve` command, the command-line tool. This
//! is what they all call.
//!
//! ```text
//!   jatayu-core      the domain: records, crypto, storage, iCalendar, search
//!   jatayu-vault     wires the core to a backend; platform paths
//!   jatayu-service   THIS: the command surface, the feeds, the assistant
//!   jatayu-app       a window, a tray, a media protocol
//!   jatayu-server    a socket, a certificate, and paired devices
//!   jatayu-cli       a terminal
//! ```
//!
//! # One surface
//!
//! [`Service::call`] runs any command by name from JSON and answers with JSON.
//! The interface calls it, the CLI calls it, the server exposes it over a
//! socket and over TLS, and the assistant's tools sit beside it. There is
//! deliberately no second API: a browser extension saving an article calls the
//! same `add_item` the library's capture line calls, and inherits the same
//! rules about what a lookup may overwrite.
//!
//! Not everything is JSON in and JSON out, and each exception has its own
//! entry point rather than a special case inside `call`: attachments
//! ([`Service::put_blob`], [`Service::blob_range`]), because a hundred
//! megabytes of video should not be an array of numbers; a turn of the
//! assistant ([`Service::send_message`]), because it answers with a stream
//! rather than one value; and an export of a whole vault, which is JSON but
//! chunked for the same reason an attachment is not one either -- see
//! [`domains::transfer`] and [`transfers`].
//!
//! # What is deliberately absent
//!
//! Opening a vault, creating one, and deciding which one this session is about.
//! Those decide what a service *is*, and they belong to whatever owns the
//! process. A service is handed a vault; it does not go looking for one.

pub mod accountcal;
pub mod agent;
pub mod arrivals;
pub mod asking;
pub mod backup;
pub mod brief;
pub mod browser;
pub mod calendar_refresh;
pub mod catalogue;
pub mod chat;
pub mod clock;
pub mod command;
pub mod connections;
pub(crate) mod covers;
pub mod ctx;
pub(crate) mod deadlines;
pub mod decision;
pub(crate) mod delivery;
pub mod desk;
pub mod deskwrite;
pub mod documents;
pub mod domains;
pub mod error;
pub mod events;
pub mod extract;
pub(crate) mod feeds;
pub mod files;
pub mod filing;
pub mod glance;
pub mod health;
pub mod http;
pub mod idempotency;
pub mod illustrate;
pub mod images;
pub mod infer;
pub mod interview;
pub mod jobs;
pub mod keepintouch;
pub mod listen;
pub mod llm;
pub mod local;
pub mod mail;
pub mod maps;
pub mod meeting;
pub mod modellist;
pub mod money;
pub mod news;
pub mod notices;
pub mod pictures;
pub mod push;
pub mod quick;
pub(crate) mod reach;
pub(crate) mod reminders;
pub mod retry;
pub(crate) mod runtime;
pub mod scheduler;
pub(crate) mod scratch;
pub mod service;
pub mod shellview;
pub mod signin;
pub mod speech;
pub mod supervisor;
pub(crate) mod textstream;
pub(crate) mod token_cache;
pub(crate) mod touched;
pub(crate) mod transfers;
pub(crate) mod trouble;
pub(crate) mod userstate;
pub mod voice;
pub mod weather;
pub(crate) mod weather_cache;
pub(crate) mod webpage;
pub mod websearch;
pub(crate) mod writing_layout;

pub use command::{Command, Signature};
pub use ctx::{Caller, Ctx, Scope};
pub use delivery::inert as inert_markdown;
pub use error::{CommandError, CommandResult};
pub use events::{Change, EventSink, Kind, Level, Notification, Op, Reach, Silent};
pub use service::{PROTOCOL, Service, blocking};
