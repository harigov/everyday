//! The domains, and the table they add up to.
//!
//! Adding an app to this application is adding a module here and a line to
//! [`CATALOG`]. Nothing else in the service learns about it: authorisation is
//! the [`Scope`](crate::ctx::Scope) each command declares, live refresh is the
//! [`Kind`](crate::events::Kind) it declares, and the generated client is built
//! from the signatures. There is no central match to extend and no map from a
//! command name to anything, which is the point -- a central map is exactly the
//! sort of list the fifth app forgets to update.

pub mod accounts;
pub mod assistant;
pub mod backup;
pub mod briefs;
pub mod calendars;
pub mod chat;
pub mod clip;
pub mod connections;
pub mod documents;
pub mod downloads;
pub mod files;
pub mod filing;
pub mod glance;
pub mod growth;
pub mod health;
pub mod images;
pub mod insights;
pub mod jobs;
pub mod journals;
pub mod karma;
pub mod library;
pub mod mail;
pub mod mailcleanup;
pub mod mailfollowup;
pub mod mailsearch;
pub mod mailsorting;
pub mod mailsync;
pub mod mailunsub;
pub mod mailview;
pub mod mailwrite;
pub mod meetings;
pub mod meta;
pub mod models;
pub mod money;
pub mod news;
pub mod newsclean;
pub mod newsmail;
pub mod notes;
pub mod notices;
pub mod phones;
pub mod podcasts;
pub mod proactive;
pub mod proposals;
pub mod purpose;
pub mod quick;
pub mod ranking;
pub mod rendering;
pub mod routines;
pub mod screentime;
pub mod setup;
pub mod shellview;
pub mod signin;
pub mod speech;
pub mod summaries;
pub mod tasks;
pub mod templates;
pub mod trackers;
pub mod transcribing;
pub mod transcripts;
pub mod transfer;
pub mod trash;
pub mod upnext;
pub mod vault;
pub mod voice;
pub mod weather;
pub mod web;
pub mod writing;

use crate::command::Command;
use serde::Deserialize;

/// The arguments of a command that takes none.
///
/// Here rather than in whichever domain happened to need it first. It was
/// `vault`'s, imported from there by eight other modules -- while two more had
/// quietly declared a second copy beside their own commands. One empty struct,
/// in the module every domain is already a child of.
///
/// A struct rather than `()`: arguments arrive as a JSON object, and an object
/// is what `{}` deserialises into.
#[derive(Deserialize)]
pub struct Nothing {}

/// Every command, in the order a person would read them.
///
/// Flattened once on first use rather than declared as one `static`: there is
/// no const way to concatenate slices, and a build script that generated one
/// would put the table somewhere nobody thinks to look.
pub fn catalog() -> &'static [&'static Command] {
    static ALL: std::sync::OnceLock<Vec<&'static Command>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        [
            vault::COMMANDS,
            backup::COMMANDS,
            connections::COMMANDS,
            accounts::COMMANDS,
            journals::COMMANDS,
            tasks::COMMANDS,
            calendars::COMMANDS,
            insights::COMMANDS,
            library::COMMANDS,
            clip::COMMANDS,
            mail::COMMANDS,
            mailcleanup::COMMANDS,
            mailunsub::COMMANDS,
            mailsorting::COMMANDS,
            mailfollowup::COMMANDS,
            mailsearch::COMMANDS,
            mailview::COMMANDS,
            mailsync::COMMANDS,
            mailwrite::COMMANDS,
            news::COMMANDS,
            newsmail::COMMANDS,
            newsclean::COMMANDS,
            podcasts::COMMANDS,
            downloads::COMMANDS,
            upnext::COMMANDS,
            ranking::COMMANDS,
            transcribing::COMMANDS,
            rendering::COMMANDS,
            summaries::COMMANDS,
            money::COMMANDS,
            screentime::COMMANDS,
            files::COMMANDS,
            documents::COMMANDS,
            health::COMMANDS,
            meetings::COMMANDS,
            notes::COMMANDS,
            notices::COMMANDS,
            phones::COMMANDS,
            templates::COMMANDS,
            trackers::COMMANDS,
            karma::COMMANDS,
            glance::COMMANDS,
            shellview::COMMANDS,
            filing::COMMANDS,
            purpose::COMMANDS,
            routines::COMMANDS,
            briefs::COMMANDS,
            jobs::COMMANDS,
            proposals::COMMANDS,
            signin::COMMANDS,
            speech::COMMANDS,
            voice::COMMANDS,
            images::COMMANDS,
            transcripts::COMMANDS,
            transfer::COMMANDS,
            trash::COMMANDS,
            web::COMMANDS,
            weather::COMMANDS,
            assistant::COMMANDS,
            proactive::COMMANDS,
            growth::COMMANDS,
            models::COMMANDS,
            setup::COMMANDS,
            chat::COMMANDS,
            quick::COMMANDS,
            writing::COMMANDS,
            meta::COMMANDS,
        ]
        .into_iter()
        .flatten()
        .collect()
    })
}
