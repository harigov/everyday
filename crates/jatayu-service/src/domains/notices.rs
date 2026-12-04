//! Notices: what the router told the person, their standing requests and
//! choices, being away, and the helpers it follows -- see
//! [`crate::notices`] and `jatayu_core::notice`.
//!
//! Scoped `Agent`, as the assistant's settings and book are. A notice's own
//! text may be about mail or health, so a reader is shown, and may answer or
//! mark, only the notices whose domain its scopes cover (see [`may_see`]):
//! one it may not see is answered as if it were not there at all.
//!
//! What the person sets here is checked on the way in rather than quietly
//! trimmed: a standing request "until" a time already gone, or a limit of a
//! thousand interruptions an hour, is a mistake to say back, not to keep.

use std::collections::HashSet;
use std::sync::Arc;

use jatayu_core::notice::{
    Away, Channel, MAX_DETAIL_CHARS, Notice, NoticeSettings, SOURCES, SourceInfo, SourcePref,
    StandingRequest, Until, Urgency,
};
use jatayu_core::{ConnectionId, NoticeId, Vault};
use jiff::Timestamp;
use serde::Deserialize;

use super::Nothing;
use crate::command;
use crate::connections::helpers::HelperView;
use crate::ctx::{Caller, Ctx, Scope};
use crate::error::{CommandError, CommandResult, codes};
use crate::service::{Service, blocking};

/// The most notices one list answers with.
const MAX_LISTED: usize = 200;

/// The longest a standing request's `about` may be, in characters: a
/// helper's name or a sender, with room to spare. The same bound
/// `StandingRequest::new` clips to, refused here so nothing is cut silently.
const MAX_ABOUT_CHARS: usize = 200;

/// The longest what the person said may be, in characters, for a standing
/// request or being away. `StandingRequest::new` clips to the same.
const MAX_SAID_CHARS: usize = 500;

/// The most interruptions an hour the person may allow the router. Two a
/// minute is already no limit at all; more is a typing slip.
const MAX_LIMIT_PER_HOUR: u32 = 120;

/// The longest answer, in characters. Words passed on to a helper are the
/// longest kind, and a notice's own detail is held to the same.
const MAX_ANSWER_CHARS: usize = MAX_DETAIL_CHARS;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ListNotices {
    /// Only those still open.
    pub open: bool,
    /// At most this many, newest first. Default and cap: 200.
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveNoticePrefs {
    pub prefs: Vec<SourcePref>,
    pub limit_per_hour: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddStandingRequest {
    pub source: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub channel: Option<Channel>,
    #[serde(default)]
    pub urgency: Option<Urgency>,
    pub until: Until,
    #[serde(default)]
    pub said: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndStandingRequest {
    pub id: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SetAway {
    /// When they are back, if they said.
    pub until: Option<jiff::Timestamp>,
    pub said: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerNotice {
    pub id: NoticeId,
    pub answer: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkNoticesSeen {
    pub ids: Vec<NoticeId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowHelpers {
    pub connection: ConnectionId,
}

/// Whether a reader holding `ctx`'s scopes may be shown `notice`: the scope
/// its domain names, or -- with no domain, or one no scope is called --
/// every scope. A mail's notice carries its sender and subject, which a
/// token holding `Agent` but not `Mail` must not read here when it could
/// not read them in Mail.
fn may_see(ctx: &Ctx, notice: &Notice) -> bool {
    match notice.domain.as_deref().and_then(Scope::parse) {
        Some(scope) => ctx.holds(scope),
        None => ctx.holds(Scope::All),
    }
}

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new(codes::INVALID, message)
}

fn no_such_source(key: &str) -> CommandError {
    invalid(format!("there is no source called \u{201c}{key}\u{201d}"))
}

/// Refuse `text` longer than `max` characters, naming it as `what`.
fn check_length(what: &str, text: &str, max: usize) -> CommandResult<()> {
    if text.trim().chars().count() > max {
        return Err(invalid(format!("{what} can be at most {max} characters")));
    }
    Ok(())
}

/// A time somebody named as still to come, refused when it has already
/// passed: a request or an absence that would end the moment it began.
fn check_future(at: Timestamp, now: Timestamp) -> CommandResult<()> {
    if at <= now {
        return Err(invalid("that time has already passed"));
    }
    Ok(())
}

/// A notice that is there and that `ctx` may see, or "not found" -- the
/// same answer for both, so a narrow reader learns nothing of a notice
/// outside its scopes, not even that it exists.
fn visible_notice(svc: &Service, ctx: &Ctx, id: NoticeId) -> CommandResult<Notice> {
    match svc.notice_by_id(id) {
        Some(notice) if may_see(ctx, &notice) => Ok(notice),
        _ => Err(jatayu_core::Error::not_found("notice", id).into()),
    }
}

async fn list_notices(
    svc: Arc<Service>,
    ctx: Ctx,
    args: ListNotices,
) -> CommandResult<Vec<Notice>> {
    svc.require()?;
    let limit = args.limit.unwrap_or(MAX_LISTED).clamp(1, MAX_LISTED);
    // The log is newest last as recorded; reversing first and then sorting
    // stably keeps the later-recorded of two notices made in the same
    // instant first, as a reader expects.
    let mut out: Vec<Notice> = svc
        .notices_now()
        .into_iter()
        .rev()
        .filter(|n| !args.open || n.is_open())
        .filter(|n| may_see(&ctx, n))
        .collect();
    out.sort_by_key(|n| std::cmp::Reverse(n.created_at));
    out.truncate(limit);
    Ok(out)
}

async fn notice_settings(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<NoticeSettings> {
    let vault = svc.require()?;
    blocking(move || Ok(vault.notice_settings()?)).await
}

async fn notice_sources(
    _svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Vec<SourceInfo>> {
    Ok(SOURCES.to_vec())
}

async fn save_notice_prefs(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SaveNoticePrefs,
) -> CommandResult<NoticeSettings> {
    let vault = svc.require()?;
    if args.limit_per_hour > MAX_LIMIT_PER_HOUR {
        return Err(invalid(format!(
            "at most {MAX_LIMIT_PER_HOUR} interruptions an hour (0 for no limit)"
        )));
    }
    {
        let mut seen = HashSet::new();
        for pref in &args.prefs {
            if jatayu_core::notice::source(&pref.source).is_none() {
                return Err(no_such_source(&pref.source));
            }
            // The router reads the first choice for a source and would never
            // see a second; saying so beats keeping one nobody can change.
            if !seen.insert(pref.source.as_str()) {
                return Err(invalid(format!(
                    "there are two choices for \u{201c}{}\u{201d}; keep one",
                    pref.source
                )));
            }
        }
    }
    blocking(move || {
        let (settings, ()) = vault.update_notice_settings(|s| {
            s.prefs = args.prefs;
            s.limit_per_hour = args.limit_per_hour;
            Ok(())
        })?;
        Ok(settings)
    })
    .await
}

async fn add_standing_request(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: AddStandingRequest,
) -> CommandResult<StandingRequest> {
    let vault = svc.require()?;
    let now = svc.now();
    let source = args.source.trim();
    if source != "*" && jatayu_core::notice::source(source).is_none() {
        return Err(no_such_source(source));
    }
    check_length("What it is about", &args.about, MAX_ABOUT_CHARS)?;
    check_length("What you said", &args.said, MAX_SAID_CHARS)?;
    if let Until::At { at } = &args.until {
        check_future(*at, now)?;
    }
    let request = StandingRequest::new(
        source,
        args.about,
        args.channel,
        args.urgency,
        args.until,
        args.said,
        now,
    );
    blocking(move || add_request(&vault, request, now)).await
}

/// Keep `request` among the person's standing requests, at most
/// `jatayu_core::notice::MAX_STANDING` of them (`NoticeSettings::add` drops
/// ended ones first). One "until the end of your day" is given the moment
/// that day ends now, from the person's night as their settings say, so the
/// list can show it and a later change to quiet hours does not stretch a
/// request made before it. Answers what was kept.
pub(crate) fn add_request(
    vault: &Vault,
    mut request: StandingRequest,
    now: Timestamp,
) -> CommandResult<StandingRequest> {
    if request.until == Until::EndOfDay {
        request.ends_at = jatayu_core::notice::end_of_day(&vault.agent_settings()?, now);
    }
    let kept = request.clone();
    vault.update_notice_settings(|s| {
        s.add(request);
        Ok(())
    })?;
    Ok(kept)
}

async fn end_standing_request(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: EndStandingRequest,
) -> CommandResult<NoticeSettings> {
    let vault = svc.require()?;
    let now = svc.now();
    blocking(move || {
        let (settings, found) = vault.update_notice_settings(|s| {
            let found = s.standing.iter_mut().find(|r| r.id == args.id && r.is_active());
            Ok(match found {
                Some(r) => {
                    r.end("you asked me to stop", now);
                    true
                }
                None => false,
            })
        })?;
        if !found {
            return Err(jatayu_core::Error::not_found("standing request", &args.id).into());
        }
        Ok(settings)
    })
    .await
}

async fn set_away(svc: Arc<Service>, _ctx: Ctx, args: SetAway) -> CommandResult<NoticeSettings> {
    let vault = svc.require()?;
    let now = svc.now();
    check_length("What you said", &args.said, MAX_SAID_CHARS)?;
    if let Some(until) = args.until {
        check_future(until, now)?;
    }
    blocking(move || {
        let (settings, ()) = vault.update_notice_settings(|s| {
            // Already away and saying so again -- "actually, back at five" --
            // moves the return, not the leaving: "while you were out" counts
            // from when they left.
            let since = s.away.as_ref().filter(|_| s.is_away(now)).map_or(now, |a| a.since);
            s.away = Some(Away { said: args.said.trim().to_string(), since, until: args.until });
            Ok(())
        })?;
        Ok(settings)
    })
    .await
}

async fn end_away(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<NoticeSettings> {
    let vault = svc.require()?;
    blocking(move || {
        let (settings, ()) = vault.update_notice_settings(|s| {
            s.away = None;
            Ok(())
        })?;
        Ok(settings)
    })
    .await
}

/// Answer a notice from the interface: a tap on one of its answers, or the
/// words typed for a helper. Recorded as given where the caller is (see
/// [`answered_on`]).
///
/// Never the assistant's to call here, running a routine by itself: an
/// answer can allow a helper to do something, and the assistant answers
/// through its own tool, which holds it to the heard-right check and asks
/// the person when in doubt (see `crate::notices::relay`).
async fn answer_notice(svc: Arc<Service>, ctx: Ctx, args: AnswerNotice) -> CommandResult<String> {
    if matches!(ctx.caller, Caller::Assistant(_)) {
        return Err(CommandError::new(
            codes::FORBIDDEN,
            "only you can answer a notice; the assistant asks you first",
        ));
    }
    svc.require()?;
    let answer = args.answer.trim();
    if answer.is_empty() {
        return Err(invalid("say what your answer is"));
    }
    check_length("An answer", answer, MAX_ANSWER_CHARS)?;
    visible_notice(&svc, &ctx, args.id)?;
    svc.answer_notice(args.id, answer, answered_on(&ctx.caller)).await.map_err(invalid)
}

/// The channel an answer through a command was given on, by who called.
///
/// This computer's own windows, a paired desk and the command line on this
/// computer are the person at a desk: the desktop. A paired phone or a
/// browser is the person away from it, whom the router reaches through
/// their chat -- the channel "my phone" names ([`Channel::parse`]) -- so an
/// answer from one is recorded as given there. The assistant never answers
/// through the command (refused before this is asked); its own tool records
/// the channel it was spoken to on.
fn answered_on(caller: &Caller) -> Channel {
    match caller {
        Caller::Local | Caller::Window(_) | Caller::Desktop(_) | Caller::Socket => Channel::Desktop,
        Caller::Device(_) => Channel::Chat,
        Caller::Assistant(_) => Channel::Thread,
    }
}

/// Mark notices as looked at. An id the caller may not see, or one the log
/// no longer holds, is passed over rather than refused: the list it came
/// from may be a few seconds old.
async fn mark_notices_seen(
    svc: Arc<Service>,
    ctx: Ctx,
    args: MarkNoticesSeen,
) -> CommandResult<()> {
    svc.require()?;
    if args.ids.is_empty() {
        return Ok(());
    }
    let visible: HashSet<NoticeId> =
        svc.notices_now().iter().filter(|n| may_see(&ctx, n)).map(|n| n.id).collect();
    let ids: Vec<NoticeId> = args.ids.into_iter().filter(|id| visible.contains(id)).collect();
    svc.mark_notices_seen(&ids);
    Ok(())
}

async fn follow_helpers(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: FollowHelpers,
) -> CommandResult<String> {
    let vault = svc.require()?;
    let (connection, spec) = {
        let vault = vault.clone();
        blocking(move || {
            let connection = vault.connection(args.connection)?;
            let spec = crate::connections::helpers::spec_of(&vault, &connection.name);
            Ok((connection, spec))
        })
        .await?
    };
    // Which service a connection is, is what its server said the last time
    // it answered; one never checked has said nothing yet.
    if spec.is_none() {
        return Err(invalid(format!(
            "\u{201c}{}\u{201d} has no helpers I know how to follow. If it should, check the \
             connection, so its server can say what it is",
            connection.name
        )));
    }
    let id = crate::connections::helpers::start_following(&svc, &vault, &connection.name, None)
        .await
        .map_err(invalid)?;
    Ok(id.to_string())
}

async fn list_helpers(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Vec<HelperView>> {
    let vault = svc.require()?;
    crate::connections::helpers::list(&svc, &vault)
        .await
        .map_err(|why| CommandError::new(codes::UNREACHABLE, why))
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "list_notices", scope: Agent, effect: Read,
        args: ListNotices, returns: "Notice[]",
        signature: &[("open", "boolean", false), ("limit", "number", false)],
        run: list_notices,
    },
    command! {
        name: "notice_settings", scope: Agent, effect: Read,
        args: Nothing, returns: "NoticeSettings", signature: &[],
        run: notice_settings,
    },
    command! {
        name: "notice_sources", scope: Agent, effect: Read,
        args: Nothing, returns: "NoticeSource[]", signature: &[],
        run: notice_sources,
    },
    command! {
        name: "save_notice_prefs", scope: Agent, effect: Write,
        change: Notice / Updated,
        args: SaveNoticePrefs, returns: "NoticeSettings",
        signature: &[("prefs", "SourcePref[]", true), ("limitPerHour", "number", true)],
        run: save_notice_prefs,
    },
    command! {
        name: "add_standing_request", scope: Agent, effect: Write,
        change: Notice / Created,
        args: AddStandingRequest, returns: "StandingRequest",
        signature: &[
            ("source", "string", true),
            ("about", "string", false),
            ("channel", "NoticeChannel", false),
            ("urgency", "NoticeUrgency", false),
            ("until", "NoticeUntil", true),
            ("said", "string", false),
        ],
        run: add_standing_request,
    },
    command! {
        name: "end_standing_request", scope: Agent, effect: Write,
        change: Notice / Updated,
        args: EndStandingRequest, returns: "NoticeSettings",
        signature: &[("id", "string", true)],
        run: end_standing_request,
    },
    command! {
        name: "set_away", scope: Agent, effect: Write,
        change: Notice / Updated,
        args: SetAway, returns: "NoticeSettings",
        signature: &[("until", "string", false), ("said", "string", false)],
        run: set_away,
    },
    command! {
        name: "end_away", scope: Agent, effect: Write,
        change: Notice / Updated,
        args: Nothing, returns: "NoticeSettings", signature: &[],
        run: end_away,
    },
    command! {
        name: "answer_notice", scope: Agent, effect: Write,
        args: AnswerNotice, returns: "string",
        signature: &[("id", "NoticeId", true), ("answer", "string", true)],
        run: answer_notice,
    },
    command! {
        name: "mark_notices_seen", scope: Agent, effect: Write,
        args: MarkNoticesSeen, returns: "void",
        signature: &[("ids", "NoticeId[]", true)],
        run: mark_notices_seen,
    },
    command! {
        name: "follow_helpers", scope: Agent, effect: Write,
        change: Job / Created,
        args: FollowHelpers, returns: "string",
        signature: &[("connection", "ConnectionId", true)],
        run: follow_helpers,
    },
    command! {
        name: "list_helpers", scope: Agent, effect: Read,
        args: Nothing, returns: "HelperView[]", signature: &[],
        run: list_helpers,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_recorded_as_given_where_the_person_gave_it() {
        for at_a_desk in [
            Caller::Local,
            Caller::Window("window:app-mail".into()),
            Caller::Desktop("laptop".into()),
            Caller::Socket,
        ] {
            assert_eq!(answered_on(&at_a_desk), Channel::Desktop, "{at_a_desk:?}");
        }
        for away in [Caller::Device("phone".into()), Caller::Device("web-peer:100.64.0.9".into())] {
            assert_eq!(answered_on(&away), Channel::Chat, "{away:?}");
        }
    }
}
