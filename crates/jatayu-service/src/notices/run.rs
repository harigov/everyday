//! The router's own loop: route what was recorded, save the log, end
//! standing requests whose time came, tell "while you were out", send
//! batches, and escalate what must reach the person.
//!
//! # Things decided here
//!
//! - **Cheap when nothing was asked for.** With no standing request and
//!   nobody away, a notice today's path delivered is not even planned: the
//!   rules would give it nothing more ([`jatayu_core::notice::plan`], rule
//!   4), and working out where the person is costs a settings read. A pass
//!   with nothing to do reads the person's notice settings and stops.
//! - **The hourly limit counts only the router's own choices**: a channel
//!   [`plan`] picked for a notice nobody asked about (its rule 5). What a
//!   standing request or being away sends, an escalation, a batch and the
//!   router's own notes do not count -- the person asked for those, one way
//!   or another -- and neither do today's deliveries (`docs/plans/notices.md`).
//! - **The vault is written from here only**, at most every [`SAVE_EVERY`],
//!   with no change event: the log is bookkeeping, and a process that may
//!   not write (a read-only command line) keeps it in memory.
//! - **A standing request ends once, and says so once**: the end is saved
//!   first, and the person is told only after the save went through, so a
//!   process that cannot write never tells them about an end it could not
//!   keep.
//! - **The router's own notes** (a request ended, a batch, "while you were
//!   out") are kept in the log and delivered at once on the channel chosen
//!   here, not planned again: nothing the person asked for is about them.
//! - **No std lock is held across an `.await`.** The loop runs inside the
//!   jobs worker's task, whose future must be `Send`.
//! - **No delivery holds up the loop.** Each notice's deliveries run on a
//!   task of their own ([`dispatch`]), and a pass waits for them only
//!   [`WAIT_FOR_DELIVERIES`]: a call nobody picks up rings for minutes, a
//!   chat post on a link that hangs waits two, and a permission request
//!   that came in meanwhile is not to wait behind either.

use std::sync::Arc;
use std::time::{Duration, Instant};

use jatayu_core::notice::{
    BATCH_EVERY, Channel, ESCALATE_AFTER, HelperAsk, Hold, Notice, NoticeAnswered, NoticeSettings,
    NoticeState, PersonNow, Reply, StandingRequest, Urgency, auto_channel, away_digest,
    matching_request, next_escalation, plan, request_ends,
};
use jatayu_core::{NoticeId, Vault};
use jiff::Timestamp;
use tokio::sync::watch as signal;
use tokio::task::JoinHandle;

use super::{
    Loaded, Shared, VaultMark, Work, channels, escalates, is_own_note, lock, settled_words,
    situation,
};
use crate::events::{Change, Kind, Op};
use crate::service::{Service, blocking};

/// How often the loop looks when nothing wakes it.
pub(crate) const EVERY: Duration = Duration::from_secs(15);

/// The most often the log is written to the vault: a sync that raises a
/// notification a message must not rewrite the whole log for each.
pub(crate) const SAVE_EVERY: Duration = Duration::from_secs(5);

/// How long a pass waits for the deliveries it started before it goes on
/// without them. What is quick -- the desktop, the panel, a voice session,
/// a chat post on a good link -- is written down before the pass saves the
/// log; a call that rings or a post that hangs carries on by itself and
/// writes down what came of it when it is done.
pub(crate) const WAIT_FOR_DELIVERIES: Duration = Duration::from_secs(2);

/// The title of the note that says a standing request ended.
pub(crate) const ENDED_TITLE: &str = "Standing request";

/// The title of "while you were out".
pub(crate) const WHILE_OUT_TITLE: &str = "While you were out";

/// The sources whose notices only the router delivers: when a standing
/// request about one ends, where they go next is the router's own choice,
/// and worth saying. Every other source's notices go back to their own
/// path, as they always went.
const ROUTED_SOURCES: &[&str] = &["helpers"];

/// Run the router until `stop` says otherwise. Spawned beside the jobs
/// worker (see `jobs::run`), on the same stop signal.
pub async fn run(service: Arc<Service>, mut stop: signal::Receiver<bool>) {
    loop {
        if *stop.borrow() {
            break;
        }
        tokio::select! {
            _ = service.router().shared.wake.notified() => {}
            _ = tokio::time::sleep(EVERY) => {}
            _ = stop.changed() => break,
        }
        if *stop.borrow() {
            break;
        }
        pass(&service).await;
    }
    // What was recorded since the last write, kept before the loop goes.
    if let Some(vault) = service.get() {
        save(&service.router().shared, &vault, true).await;
    }
}

/// One pass of the loop.
pub(crate) async fn pass(service: &Arc<Service>) {
    let shared = service.router().shared.clone();
    shared.set_clock(service.clock());
    let Some(vault) = service.get() else { return };
    if !vault.is_unlocked() {
        return;
    }
    {
        let (shared, vault) = (shared.clone(), vault.clone());
        let loaded = blocking(move || {
            shared.ensure_loaded(&vault);
            Ok(())
        })
        .await;
        if loaded.is_err() {
            return;
        }
    }
    let now = service.now();
    let mut work: Vec<Work> = lock(&shared.queue).drain(..).collect();
    let settings = {
        let vault = vault.clone();
        blocking(move || Ok(vault.notice_settings()?)).await.unwrap_or_else(|e| {
            tracing::warn!(error = %e.message, "the router could not read the notice settings");
            NoticeSettings::default()
        })
    };
    // Nothing asked for: today's paths delivered their own, and that is
    // the whole of it -- unless a phone has the web app's notifications,
    // which asked for what reaches the desktop to reach it too while they
    // are away from the desk (see `plan`).
    let phones = if work.is_empty() {
        false
    } else {
        let (service, vault) = (service.clone(), vault.clone());
        blocking(move || Ok(service.phone_count(&vault) > 0)).await.unwrap_or(false)
    };
    if settings.active().is_empty() && settings.away.is_none() && !phones {
        let loaded = lock(&shared.log);
        work.retain(|w| match w {
            Work::Route { id, .. } => loaded.log.get(*id).is_some_and(|n| n.is_open() && !n.legacy),
        });
    }
    let escalations = due_escalations(&shared, now);
    if !work.is_empty() || busy(&shared, &settings, &escalations) {
        let person = situation::person_now_for(service, &vault, false).await;
        if !person.quiet {
            work.extend(release_quiet(&shared));
        }
        let mut started = Vec::new();
        for item in work {
            match item {
                Work::Route { id, legacy } => {
                    started.extend(route(service, &shared, id, legacy, &person, &settings))
                }
            }
        }
        started.extend(flush_batch(service, &shared, &person, &settings));
        if vault.is_writable() {
            started.extend(standing(service, &shared, &vault, &person, &settings).await);
            started.extend(away(service, &shared, &vault, &person, &settings).await);
        }
        for stale in escalations {
            // Read again: one answered or seen since the pass began is not
            // tried again -- no call about what is already answered.
            let fresh = {
                let loaded = lock(&shared.log);
                loaded.log.get(stale.id).filter(|n| escalates(n, &loaded.held.escalating)).cloned()
            };
            if let Some(notice) = fresh
                && let Some(channel) = next_escalation(&notice, &person)
            {
                started.push(dispatch(service, &shared, notice, vec![channel], false, |_| {}));
            }
        }
        wait_a_little(started).await;
        lock(&shared.presence).was_at_desk = person.at_desk;
    }
    {
        let mut loaded = lock(&shared.log);
        if loaded.log.expire(now) > 0 {
            loaded.dirty = true;
        }
        let Loaded { log, held, .. } = &mut *loaded;
        held.escalating.retain(|id| log.get(*id).is_some_and(|n| n.is_open()));
    }
    save(&shared, &vault, false).await;
}

/// Whether there is anything for this pass to do besides routing: a
/// standing request to watch, an away to end, something held, something
/// to escalate.
fn busy(shared: &Shared, settings: &NoticeSettings, escalations: &[Notice]) -> bool {
    if !settings.active().is_empty() || settings.away.is_some() || !escalations.is_empty() {
        return true;
    }
    if lock(&shared.presence).away_seen.is_some() {
        return true;
    }
    let loaded = lock(&shared.log);
    !loaded.held.batch.is_empty() || !loaded.held.quiet.is_empty()
}

/// Decide with [`plan`] what more the notice `id` needs, and start it: the
/// task delivering it, when there is anything to deliver.
fn route(
    service: &Arc<Service>,
    shared: &Arc<Shared>,
    id: NoticeId,
    mut legacy: Vec<Channel>,
    person: &PersonNow,
    settings: &NoticeSettings,
) -> Option<JoinHandle<()>> {
    let notice = shared.get(id)?;
    if !notice.is_open() {
        return None;
    }
    // What already reached the person counts as used, whoever sent it, and
    // so does what is on its way: a notice routed again (merged, or back
    // after quiet hours) is not said twice. A thread line or a hold told
    // nobody.
    let told = notice
        .deliveries
        .iter()
        .filter(|d| d.ok && !matches!(d.channel, Channel::Thread | Channel::Brief))
        .map(|d| d.channel);
    for channel in told.chain(shared.in_flight(id)) {
        if !legacy.contains(&channel) {
            legacy.push(channel);
        }
    }
    let now = person.now;
    let decided = plan(&notice, &legacy, person, settings, shared.interruptions_last_hour(now));
    if decided.escalate {
        lock(&shared.log).held.escalating.insert(id);
    }
    if decided.hold != Hold::No {
        hold_back(shared, id, decided.hold, &legacy, &decided.why, now);
    }
    if decided.channels.is_empty() {
        return None;
    }
    // What today's path delivered and the router only carried on to the
    // phone -- the desktop's notification, pushed while they are away from
    // the desk -- is today's delivery, and never counts against the limit.
    let counts = !notice.legacy && on_its_own_account(&notice, settings, now);
    Some(dispatch(service, shared, notice, decided.channels, counts, |_| {}))
}

/// Whether [`plan`] chose the channels it gave `notice` on the router's own
/// account (its rule 5): no standing request matches the notice and the
/// person is not away. Rules 1 and 4 give no channels, so a plan with
/// channels and neither of these is rule 5's. Only these count against the
/// hourly limit -- the one the same rule weighs them against.
fn on_its_own_account(notice: &Notice, settings: &NoticeSettings, now: Timestamp) -> bool {
    matching_request(settings, &notice.source, &notice.about).is_none() && !settings.is_away(now)
}

/// Hold the notice `id` for a later moment, saying why in its log.
fn hold_back(
    shared: &Shared,
    id: NoticeId,
    hold: Hold,
    legacy: &[Channel],
    why: &str,
    now: Timestamp,
) {
    let mut loaded = lock(&shared.log);
    let Loaded { log, held, dirty, .. } = &mut *loaded;
    let Some(notice) = log.get_mut(id) else { return };
    notice.held = true;
    // A batch's members are known again after a restart by this word in
    // their log (see `Shared::ensure_loaded`), so it is always there.
    let why = if hold == Hold::Batch && !why.contains(super::BATCHED) {
        format!("{why} ({})", super::BATCHED)
    } else {
        why.to_string()
    };
    notice.delivered(Channel::Brief, true, why, now);
    *dirty = true;
    match hold {
        Hold::Batch => {
            if !held.batch.contains(&id) {
                held.batch.push(id);
            }
            held.batch_since.get_or_insert(now);
        }
        Hold::QuietEnds => {
            if !held.quiet.iter().any(|(held_id, _)| *held_id == id) {
                held.quiet.push((id, legacy.to_vec()));
            }
        }
        // Read by the brief and "while you were out".
        Hold::Brief | Hold::No => {}
    }
}

/// Start delivering `notice` on `channels`, one after another, on a task
/// of its own, then hand `then` whether any of them reached the person.
/// `counts`: the router chose them on its own account, so each that
/// interrupts counts against the hourly limit.
///
/// Each channel counts as on its way from now until its delivery is done
/// (see [`super::Sending`]), so the notices routed after this one in the
/// same pass weigh it against the hourly limit (when it `counts`), and the
/// next pass neither routes nor escalates it on a channel it is still being
/// tried on.
fn dispatch(
    service: &Arc<Service>,
    shared: &Arc<Shared>,
    notice: Notice,
    channels: Vec<Channel>,
    counts: bool,
    then: impl FnOnce(bool) + Send + 'static,
) -> JoinHandle<()> {
    let going: Vec<super::Sending> =
        channels.iter().map(|channel| shared.sending(notice.id, *channel, counts)).collect();
    let (service, shared) = (service.clone(), shared.clone());
    tokio::spawn(async move {
        let mut reached = false;
        for (channel, going) in channels.into_iter().zip(going) {
            reached |= send(&service, &shared, &notice, channel, counts).await;
            // Let go only once what came of it is written down.
            drop(going);
        }
        then(reached);
    })
}

/// Wait up to [`WAIT_FOR_DELIVERIES`] for the deliveries a pass started;
/// what is still going after that goes on by itself.
async fn wait_a_little(started: Vec<JoinHandle<()>>) {
    let until = tokio::time::Instant::now() + WAIT_FOR_DELIVERIES;
    for delivery in started {
        if tokio::time::timeout_at(until, delivery).await.is_err() {
            break;
        }
    }
}

/// Deliver `notice` on `channel` and write down what came of it -- an
/// interruption too, when it `counts` (see [`dispatch`]). Whether it
/// reached the person.
async fn send(
    service: &Arc<Service>,
    shared: &Shared,
    notice: &Notice,
    channel: Channel,
    counts: bool,
) -> bool {
    let (ok, detail) = channels::deliver(service, notice, channel).await;
    let now = service.now();
    if !ok {
        tracing::debug!(notice = %notice.id, channel = channel.as_str(), %detail, "a notice did not go");
    }
    shared.update(notice.id, |n| n.delivered(channel, ok, detail, now));
    if ok && counts && channel.interrupts() {
        shared.interrupted(now);
    }
    ok
}

/// The notices held for quiet hours, to route again now they are over.
fn release_quiet(shared: &Shared) -> Vec<Work> {
    let mut loaded = lock(&shared.log);
    let quiet = std::mem::take(&mut loaded.held.quiet);
    let mut out = Vec::new();
    for (id, legacy) in quiet {
        if let Some(notice) = loaded.log.get_mut(id)
            && notice.is_open()
        {
            notice.held = false;
            out.push(Work::Route { id, legacy });
        }
    }
    if !out.is_empty() {
        loaded.dirty = true;
    }
    out
}

/// Every [`BATCH_EVERY`], what was held for a batch goes as one notice, on
/// the channel the router would pick for it now. The task delivering it,
/// when one is due.
fn flush_batch(
    service: &Arc<Service>,
    shared: &Arc<Shared>,
    person: &PersonNow,
    settings: &NoticeSettings,
) -> Option<JoinHandle<()>> {
    let now = person.now;
    let members: Vec<Notice> = {
        let mut loaded = lock(&shared.log);
        let due = loaded
            .held
            .batch_since
            .is_some_and(|since| since.checked_add(BATCH_EVERY).is_ok_and(|due| now >= due));
        if !due {
            return None;
        }
        let ids = std::mem::take(&mut loaded.held.batch);
        loaded.held.batch_since = None;
        // No longer held from the moment the batch starts out, so nothing
        // else takes them up while it goes; what came of it is written on
        // each when it is done.
        let mut members = Vec::new();
        for id in ids {
            if let Some(member) = loaded.log.get_mut(id)
                && member.is_open()
                && member.held
            {
                members.push(member.clone());
                member.held = false;
            }
        }
        if !members.is_empty() {
            loaded.dirty = true;
        }
        members
    };
    if members.is_empty() {
        return None;
    }
    let combined = shared.keep(batch_notice(&members, now));
    let channel = auto_channel(&combined, person, settings.is_away(now));
    let after = shared.clone();
    Some(dispatch(service, shared, combined, vec![channel], false, move |ok| {
        let detail = if ok { "sent in a batch" } else { "in a batch that did not go" };
        for member in &members {
            after.update(member.id, |n| n.delivered(channel, ok, detail, now));
        }
    }))
}

/// One notice for a batch of held ones: "3 updates", each one's line with
/// who it is from, the source of the first, normal. Seen only by a reader
/// holding every scope when the batch mixes domains.
pub(crate) fn batch_notice(members: &[Notice], now: Timestamp) -> Notice {
    let count = members.len();
    let title = if count == 1 { "1 update".to_string() } else { format!("{count} updates") };
    let lines: Vec<String> = members.iter().map(line_with_whom).collect();
    let first = members.first();
    let domain = first
        .and_then(|f| f.domain.clone())
        .filter(|d| members.iter().all(|m| m.domain.as_deref() == Some(d.as_str())));
    let source = first.map_or("other", |f| f.source.as_str());
    Notice::new(source, title, lines.join("; "), Urgency::Normal, now)
        .with_detail(lines.join("\n"))
        .with_domain(domain.as_deref())
}

/// A notice's line, with who it is from unless the line already starts
/// with it.
fn line_with_whom(notice: &Notice) -> String {
    let (text, title) = (notice.text.trim(), notice.title.trim());
    if title.is_empty() || text.to_lowercase().starts_with(&title.to_lowercase()) {
        text.to_string()
    } else {
        format!("{text} ({title})")
    }
}

/// Watch the standing requests that hold, and end those whose condition
/// came: saved first, one change raised, then the person told once each.
/// The tasks telling them.
async fn standing(
    service: &Arc<Service>,
    shared: &Arc<Shared>,
    vault: &Arc<Vault>,
    person: &PersonNow,
    settings: &NoticeSettings,
) -> Vec<JoinHandle<()>> {
    let now = person.now;
    let active = settings.active();
    let ending: Vec<(StandingRequest, &'static str)> = {
        let mut presence = lock(&shared.presence);
        let holds = |id: &String| active.iter().any(|r| r.id == *id);
        presence.known.retain(holds);
        presence.made_with_voice.retain(holds);
        presence.seen_away.retain(holds);
        for request in &active {
            if !presence.known.contains(&request.id) {
                presence.known.push(request.id.clone());
                if person.voice_open {
                    presence.made_with_voice.push(request.id.clone());
                }
            }
            if !person.at_desk && !presence.seen_away.contains(&request.id) {
                presence.seen_away.push(request.id.clone());
            }
        }
        active
            .iter()
            .filter_map(|request| {
                let voice_was_open = presence.made_with_voice.contains(&request.id);
                let was_away = presence.seen_away.contains(&request.id);
                let why = request_ends(request, person, voice_was_open, was_away)?;
                Some(((*request).clone(), why))
            })
            .collect()
    };
    if ending.is_empty() {
        return Vec::new();
    }
    let ends: Vec<(String, String)> =
        ending.iter().map(|(r, why)| (r.id.clone(), why.to_string())).collect();
    let written = {
        let vault = vault.clone();
        blocking(move || {
            let (_, ended) = vault.update_notice_settings(|s| {
                let mut ended = Vec::new();
                for (id, why) in &ends {
                    if let Some(request) =
                        s.standing.iter_mut().find(|r| r.id == *id && r.is_active())
                    {
                        request.end(why.clone(), now);
                        ended.push(id.clone());
                    }
                }
                Ok(ended)
            })?;
            Ok(ended)
        })
        .await
    };
    let ended = match written {
        Ok(ended) => ended,
        Err(e) => {
            tracing::debug!(error = %e.message, "a standing request's end was not saved");
            return Vec::new();
        }
    };
    if ended.is_empty() {
        // Ended elsewhere meanwhile, by whoever said so.
        return Vec::new();
    }
    service.events().changed(notice_change());
    let mut telling = Vec::new();
    for (request, why) in ending.iter().filter(|(r, _)| ended.contains(&r.id)) {
        let away = settings.is_away(now);
        let after = after_words(request, person, away);
        let note = shared.keep(
            Notice::new(
                "assistant",
                ENDED_TITLE,
                ended_line(request, why, &after),
                Urgency::Normal,
                now,
            )
            .with_domain(Some("agent")),
        );
        let channel = auto_channel(&note, person, away);
        telling.push(dispatch(service, shared, note, vec![channel], false, |_| {}));
    }
    telling
}

/// The change the person's half of notices raises when the router changes
/// it: a request ended, an away over.
fn notice_change() -> Change {
    Change {
        kind: Kind::Notice,
        op: Op::Updated,
        id: None,
        ids: Vec::new(),
        origin: Some("assistant".to_string()),
    }
}

/// "I've stopped keeping you informed about agents and helpers by voice:
/// voice mode ended. They come to your chat now."
pub(crate) fn ended_line(request: &StandingRequest, why: &str, after: &str) -> String {
    let what = if !request.about.is_empty() {
        request.about.clone()
    } else if request.source == "*" {
        "everything".to_string()
    } else {
        match jatayu_core::notice::source(&request.source) {
            Some(info) => lower_first(info.name),
            None => request.source.clone(),
        }
    };
    let how = match request.channel {
        Some(Channel::Voice) => " by voice",
        Some(Channel::Chat) => " in your chat",
        Some(Channel::Call) => " by calling you",
        Some(Channel::Desktop) => " on the desktop",
        Some(Channel::Panel) => " on the panel",
        Some(Channel::Email) => " by email",
        Some(Channel::Brief) => " in your brief",
        Some(Channel::Push) => " on your phone",
        Some(Channel::Thread) | None => "",
    };
    let mut line = format!("I've stopped keeping you informed about {what}{how}: {why}.");
    if !after.is_empty() {
        line.push(' ');
        line.push_str(after);
    }
    line
}

/// Where the request's notices go now it has ended, in a sentence.
fn after_words(request: &StandingRequest, person: &PersonNow, away: bool) -> String {
    if request.source == "*" {
        return "Everything reaches you as it did before.".into();
    }
    if !ROUTED_SOURCES.contains(&request.source.as_str()) {
        return "They reach you as they did before.".into();
    }
    let probe = Notice::new(request.source.clone(), "", "", Urgency::Normal, person.now);
    match auto_channel(&probe, person, away) {
        Channel::Chat => "They come to your chat now.".into(),
        Channel::Push => "They come to your phone now.".into(),
        Channel::Voice => "I'll still say them while voice mode is on.".into(),
        Channel::Desktop | Channel::Panel => "They come to your desktop now.".into(),
        _ => String::new(),
    }
}

/// `"Agents and helpers"` -> `"agents and helpers"`.
fn lower_first(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// End an away whose time came, or one with no time from which the person
/// came back to the desk, and tell them once what came in meanwhile -- also
/// when they ended it themselves. The task telling them.
async fn away(
    service: &Arc<Service>,
    shared: &Arc<Shared>,
    vault: &Arc<Vault>,
    person: &PersonNow,
    settings: &NoticeSettings,
) -> Option<JoinHandle<()>> {
    let now = person.now;
    let ended_since = match &settings.away {
        Some(away) => {
            let over = {
                let mut presence = lock(&shared.presence);
                presence.away_seen = Some(away.since);
                if !person.at_desk {
                    presence.away_left = Some(away.since);
                }
                let came_back = person.at_desk && presence.away_left == Some(away.since);
                away.until.map_or(came_back, |until| now >= until)
            };
            if !over {
                return None;
            }
            let since = away.since;
            let cleared = {
                let vault = vault.clone();
                blocking(move || {
                    let (_, cleared) = vault.update_notice_settings(|s| {
                        let same = s.away.as_ref().is_some_and(|a| a.since == since);
                        if same {
                            s.away = None;
                        }
                        Ok(same)
                    })?;
                    Ok(cleared)
                })
                .await
            };
            match cleared {
                Ok(true) => service.events().changed(notice_change()),
                Ok(false) => {}
                Err(e) => {
                    tracing::debug!(error = %e.message, "the end of an away was not saved");
                    return None;
                }
            }
            Some(since)
        }
        None => lock(&shared.presence).away_seen.take(),
    };
    let since = ended_since?;
    {
        let mut presence = lock(&shared.presence);
        presence.away_seen = None;
        presence.away_left = None;
        if presence.away_told_at == Some(since) {
            return None;
        }
        presence.away_told_at = Some(since);
    }
    tell_while_out(service, shared, since, person)
}

/// "While you were out": what came in since `since`, to the desk if they
/// are at it, else their chat. Nothing when nothing came. The task telling
/// them.
///
/// What came in is what sources handed over: the router's own notes are
/// left out of it (see [`is_own_note`]) -- a batch is its members, counted
/// once each, and "a request ended" or an earlier "while you were out" is
/// not news that came in.
fn tell_while_out(
    service: &Arc<Service>,
    shared: &Arc<Shared>,
    since: Timestamp,
    person: &PersonNow,
) -> Option<JoinHandle<()>> {
    let now = person.now;
    let mut came_in = shared.snapshot();
    came_in.notices.retain(|n| !is_own_note(n));
    let digest = away_digest(&came_in, since)?;
    // It mixes every source: no domain, so only a reader holding every
    // scope sees it, and no words on a lock screen.
    let note = shared.keep(
        Notice::new("assistant", WHILE_OUT_TITLE, digest.clone(), Urgency::Normal, now)
            .with_detail(digest),
    );
    let channel = if person.at_desk {
        Channel::Desktop
    } else {
        jatayu_core::notice::phone_channel(&note, person).unwrap_or(Channel::Desktop)
    };
    // What was kept for their return is in the digest: no longer held from
    // now, and marked told by it once it has gone. Picked now, so one that
    // comes in while the note is on its way is not taken for told; one
    // settled meanwhile is over, and not told as kept.
    let kept: Vec<NoticeId> = {
        let mut loaded = lock(&shared.log);
        let Loaded { log, held, dirty, .. } = &mut *loaded;
        let mut kept = Vec::new();
        for notice in log.notices.iter_mut() {
            let in_digest = notice.held
                && notice.is_open()
                && notice.created_at >= since
                && notice.id != note.id
                && !held.batch.contains(&notice.id)
                && !held.quiet.iter().any(|(id, _)| *id == notice.id);
            if in_digest {
                notice.held = false;
                kept.push(notice.id);
                *dirty = true;
            }
        }
        kept
    };
    let after = shared.clone();
    Some(dispatch(service, shared, note, vec![channel], false, move |ok| {
        for id in kept {
            after.update(id, |n| n.delivered(channel, ok, "told in while you were out", now));
        }
    }))
}

/// The must-reach notices that have gone [`ESCALATE_AFTER`] since the last
/// try with no answer: see [`super::escalates`]. One still being tried --
/// a call ringing now -- is not due again until that try is done.
fn due_escalations(shared: &Shared, now: Timestamp) -> Vec<Notice> {
    let going: Vec<NoticeId> = lock(&shared.sending).iter().map(|g| g.id).collect();
    let loaded = lock(&shared.log);
    loaded
        .log
        .notices
        .iter()
        .filter(|n| escalates(n, &loaded.held.escalating) && !going.contains(&n.id))
        .filter(|n| {
            let last = n
                .deliveries
                .iter()
                .filter(|d| !matches!(d.channel, Channel::Thread | Channel::Brief))
                .map(|d| d.at)
                .max()
                .unwrap_or(n.created_at);
            last.checked_add(ESCALATE_AFTER).is_ok_and(|due| now >= due)
        })
        .cloned()
        .collect()
}

/// Write the log to the vault when it changed: at most every
/// [`SAVE_EVERY`] unless `force`, never in a process that may not write,
/// and never a log that was loaded for another vault. A failure is a debug
/// line and another try next pass; it raises no change and never panics.
async fn save(shared: &Arc<Shared>, vault: &Arc<Vault>, force: bool) {
    if !vault.is_unlocked() || !vault.is_writable() {
        return;
    }
    let mark = VaultMark::of(vault);
    let log = {
        let mut loaded = lock(&shared.log);
        if !loaded.dirty || loaded.vault.as_ref() != Some(&mark) {
            return;
        }
        if !force && lock(&shared.last_saved).is_some_and(|at| at.elapsed() < SAVE_EVERY) {
            return;
        }
        loaded.dirty = false;
        loaded.log.clone()
    };
    *lock(&shared.last_saved) = Some(Instant::now());
    let saved = {
        let vault = vault.clone();
        blocking(move || Ok(vault.save_notice_log(&log)?)).await
    };
    if let Err(e) = saved {
        tracing::debug!(error = %e.message, "the notices log was not saved");
        lock(&shared.log).dirty = true;
    }
}

/// Answer the notice `id`: see [`Service::answer_notice`].
///
/// The first answer wins: the notice is claimed under the log's lock before
/// its reply action runs, so a second answer from another channel meanwhile
/// is refused, and one after it finds the notice answered.
pub(crate) async fn answer(
    service: &Arc<Service>,
    id: NoticeId,
    answer: &str,
    by: Channel,
) -> Result<String, String> {
    let shared = service.router().shared.clone();
    let vault = service.get();
    if let Some(vault) = &vault {
        let (shared, vault) = (shared.clone(), vault.clone());
        let _ = blocking(move || {
            shared.ensure_loaded(&vault);
            Ok(())
        })
        .await;
    }
    let words = answer.trim();
    let (notice, value, claim) = {
        let mut loaded = lock(&shared.log);
        let Some(notice) = loaded.log.get(id) else {
            return Err("There is no such notice.".into());
        };
        if !notice.is_open() {
            return Err(format!("That one was already {}.", settled_words(notice.state)));
        }
        if loaded.answering.contains(&id) {
            return Err("That one is being answered already.".into());
        }
        refuse_elsewhere(&notice.reply)?;
        let value = value_of(notice, words)?;
        let notice = notice.clone();
        let claim = Claim::take(&shared, &mut loaded, id);
        (notice, value, claim)
    };
    let outcome = match &vault {
        Some(vault) => crate::connections::helpers::answer(service, vault, &notice, &value).await,
        None => Err("No vault is open.".to_string()),
    };
    let now = service.now();
    {
        let mut loaded = lock(&shared.log);
        claim.release(&mut loaded);
        // Somebody answered it at its source first (in Paseo itself): the
        // notice is over, whatever this answer was.
        if let Err(why) = &outcome
            && why.starts_with("Somebody already answered")
            && let Some(settled) = loaded.log.get_mut(id)
        {
            settled.state = NoticeState::Resolved;
            settled.held = false;
            settled.updated_at = now;
            loaded.held.escalating.remove(&id);
            loaded.dirty = true;
        }
        if let Ok(outcome) = &outcome {
            if let Some(answered) = loaded.log.get_mut(id) {
                answered.state = NoticeState::Answered;
                answered.held = false;
                answered.answer = Some(NoticeAnswered {
                    value: value.clone(),
                    by,
                    at: now,
                    outcome: outcome.clone(),
                });
                answered.updated_at = now;
            }
            loaded.held.escalating.remove(&id);
            loaded.dirty = true;
        }
    }
    if outcome.is_ok()
        && by != Channel::Panel
        && was_put_on_panel(&notice)
        && let Some(desk) = service.desk_asker_any()
    {
        desk.withdraw(&format!("{}{id}", super::sink::OWN_KEY_PREFIX));
    }
    outcome
}

/// The claim an answer holds on its notice while the reply action runs (see
/// [`Loaded::answering`]).
///
/// Let go when dropped: the action makes calls to the helper's service
/// that may take a while, and whoever awaits it can go away meanwhile -- a
/// turn the person stopped, a phone that hung up on the command. Left
/// behind, the claim would turn every later answer away as "being answered
/// already" until the vault locked. An answer that finishes lets go itself,
/// under the same lock that writes down how it went.
struct Claim {
    shared: Option<Arc<Shared>>,
    id: NoticeId,
}

impl Claim {
    /// Claim the notice `id` in `loaded`, the log the caller holds locked.
    fn take(shared: &Arc<Shared>, loaded: &mut Loaded, id: NoticeId) -> Self {
        loaded.answering.insert(id);
        Self { shared: Some(shared.clone()), id }
    }

    /// Let go of the claim in `loaded`, the log the caller holds locked.
    fn release(mut self, loaded: &mut Loaded) {
        loaded.answering.remove(&self.id);
        self.shared = None;
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(shared) = self.shared.take() {
            lock(&shared.log).answering.remove(&self.id);
        }
    }
}

/// A notice whose answer goes somewhere other than a reply action here:
/// where to answer it, as the refusal. The gate refuses with the same words
/// before it asks ([`super::tools::answered_elsewhere`]).
fn refuse_elsewhere(reply: &Reply) -> Result<(), String> {
    match super::tools::answered_elsewhere(reply) {
        Some(why) => Err(why.into()),
        None => Ok(()),
    }
}

/// What `words` answer `notice` with: the value of the answer they name, or
/// the recommended one for a plain "yes" -- the gate's own reading
/// ([`super::relay::resolve_answer`]), so what it judged is what goes -- or,
/// for one that takes words or has no answers to pick from, the words
/// themselves.
fn value_of(notice: &Notice, words: &str) -> Result<String, String> {
    if words.is_empty() {
        return Err("An answer needs some words.".into());
    }
    if let Some(answer) = super::relay::resolve_answer(notice, words) {
        return Ok(answer.value.clone());
    }
    let takes_words = matches!(notice.reply, Reply::Helper { ask: HelperAsk::Words, .. });
    if takes_words || notice.answers.is_empty() {
        return Ok(words.to_string());
    }
    let labels: Vec<&str> = notice.answers.iter().map(|a| a.label.as_str()).collect();
    Err(format!("That one takes one of these answers: {}.", labels.join(", ")))
}

/// Whether the router put `notice` on the panel, where a card is still up.
fn was_put_on_panel(notice: &Notice) -> bool {
    notice
        .deliveries
        .iter()
        .any(|d| d.channel == Channel::Panel && d.ok && d.detail == channels::PUT_ON_PANEL)
}
