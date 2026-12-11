//! Notices: everything the assistant tells the person, from any source,
//! through one router.
//!
//! See `docs/plans/notices.md`. A **source** -- mail, a reminder, a job, a
//! routine, the assistant's own outreach, a coding agent on a connection --
//! has something to say. What it says is a [`Notice`]: one translated line,
//! who it is from, how urgent it is, the answers it takes and where an
//! answer goes. The **router** (`jatayu_service::notices`) decides when and
//! where it reaches the person -- the desktop, the panel, their phone's chat,
//! a voice session, a call -- from where they are ([`PersonNow`]), their
//! **standing requests** ("keep me informed about Paseo agents by voice until
//! voice mode ends"), whether they are **away**, and an interruption limit.
//!
//! # The promise that keeps this safe to switch on
//!
//! With no standing request, nobody away, and no new source switched on,
//! everything reaches the person exactly as it did before this module
//! existed. Today's delivery code is the router's **legacy** channel: a
//! notice a legacy path already delivered is only *recorded* (with where it
//! went), and the router adds a channel to it only when the person asked for
//! one. [`plan`] is where that rule lives.
//!
//! # Others' words
//!
//! What a source passes on -- a mail's snippet, an agent's question, a Slack
//! message -- is somebody else's writing. It can start a draft, never an
//! action: a notice's answers are acted on only when the person gives them.
//!
//! Everything here is plain data and pure rules, so it can be tested without
//! a vault, and read the same way by the service and the interface.

use crate::id::{ConversationId, JobId, NoticeId};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// The most notices the log keeps; the oldest go first.
pub const MAX_NOTICES_KEPT: usize = 500;

/// The most standing requests, active and ended, kept at once. Ended ones
/// are dropped first.
pub const MAX_STANDING: usize = 50;

/// How many times an hour the router may interrupt the person on its own
/// account -- a voice line, a phone message, a call -- before it batches what
/// is not urgent. Today's legacy deliveries never count against it.
pub const DEFAULT_LIMIT_PER_HOUR: u32 = 8;

/// How long a must-reach notice waits on one channel before the next is
/// tried.
pub const ESCALATE_AFTER: SignedDuration = SignedDuration::from_mins(10);

/// How many times a must-reach notice is tried on one channel that did not
/// take it -- a call nobody picked up, a chat link that was down -- before
/// [`next_escalation`] moves on past it. Without a limit an unanswered call
/// would ring again every [`ESCALATE_AFTER`] until somebody looked.
pub const ESCALATION_TRIES: usize = 2;

/// How long a batch of held notices waits before it is sent as one.
pub const BATCH_EVERY: SignedDuration = SignedDuration::from_mins(15);

/// How sure a recogniser must be (a probability, 0 to 1) before the
/// person's spoken words are passed on without being read back. Below it,
/// Jatayu says what it heard and waits for a yes. Not calibrated against a
/// real model yet -- see `docs/plans/notices.md`, "Heard right".
pub const MIN_HEARD_CONFIDENCE: f32 = 0.55;

/// The longest a notice's one line may be, in characters.
pub const MAX_TEXT_CHARS: usize = 400;

/// The longest a notice's detail may be, in characters.
pub const MAX_DETAIL_CHARS: usize = 4_000;

/// Associated data the person's half is sealed under.
pub fn settings_aad() -> Vec<u8> {
    b"jatayu.notice-settings.v1".to_vec()
}

/// Associated data the log half is sealed under.
pub fn log_aad() -> Vec<u8> {
    b"jatayu.notice-log.v1".to_vec()
}

// ── A notice ─────────────────────────────────────────────────────────────

/// How much a notice matters, which decides how hard the router tries.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Urgency {
    /// Good to know, never worth an interruption: held for a batch, the
    /// brief, or "while you were out".
    Low,
    /// Worth telling now when the person asked to hear about it, or batched.
    #[default]
    Normal,
    /// Needs them: a question, a decision, something stuck.
    High,
    /// Must reach them: escalates from one channel to the next until it is
    /// answered or seen.
    Critical,
}

impl Urgency {
    pub fn as_str(self) -> &'static str {
        match self {
            Urgency::Low => "low",
            Urgency::Normal => "normal",
            Urgency::High => "high",
            Urgency::Critical => "critical",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Urgency::Low),
            "normal" | "medium" => Some(Urgency::Normal),
            "high" => Some(Urgency::High),
            "critical" | "must-reach" | "must_reach" | "must reach" => Some(Urgency::Critical),
            _ => None,
        }
    }
}

/// Where a notice can reach the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    /// A line in a conversation the assistant keeps: a job's, a voice
    /// session's. A record, never counted as "told".
    Thread,
    /// A desktop notification: a toast or a banner, as the window decides.
    Desktop,
    /// A card on the desktop's panel, with the answers as buttons.
    Panel,
    /// A message in the person's own chat on their phone.
    Chat,
    /// Said aloud in a voice session that is open, at its next pause.
    Voice,
    /// A call to the person's phone.
    Call,
    /// A mail to the person's own address.
    Email,
    /// Kept for the brief, a batch, or "while you were out".
    Brief,
    /// A notification on a phone (or a browser) that has the web app on
    /// its home screen and asked for Jatayu's notifications: a Web Push,
    /// through Apple's or Google's push service, end-to-end encrypted.
    /// Last in the list so the order the rest are stored and shown in is
    /// unchanged.
    Push,
}

impl Channel {
    pub const ALL: [Channel; 9] = [
        Channel::Thread,
        Channel::Desktop,
        Channel::Panel,
        Channel::Chat,
        Channel::Voice,
        Channel::Call,
        Channel::Email,
        Channel::Brief,
        Channel::Push,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Thread => "thread",
            Channel::Desktop => "desktop",
            Channel::Panel => "panel",
            Channel::Chat => "chat",
            Channel::Voice => "voice",
            Channel::Call => "call",
            Channel::Email => "email",
            Channel::Brief => "brief",
            Channel::Push => "push",
        }
    }

    /// The channel a person or a model named, loosely: "by voice", "on my
    /// phone", "text me", "call me", "on the desktop". The little words
    /// around the name ("by", "on", "in", "my", "the", a trailing "me") are
    /// let go, so a model passing the person's phrase on still lands.
    pub fn parse(s: &str) -> Option<Self> {
        let lower = s.trim().to_lowercase();
        let mut words: Vec<&str> = lower
            .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
            .filter(|w| !w.is_empty())
            .collect();
        const LEADING: &[&str] =
            &["by", "on", "in", "into", "via", "over", "through", "to", "my", "the", "a", "your"];
        while words.first().is_some_and(|w| LEADING.contains(w)) {
            words.remove(0);
        }
        while words.last() == Some(&"me") {
            words.pop();
        }
        match words.join(" ").as_str() {
            "thread" => Some(Channel::Thread),
            "desktop" | "computer" | "notification" | "notifications" | "screen" | "popup"
            | "pop up" | "banner" | "toast" => Some(Channel::Desktop),
            "panel" | "card" => Some(Channel::Panel),
            "chat" | "matrix" | "element" | "message" | "messages" | "text" | "texts"
            | "text message" | "dm" => Some(Channel::Chat),
            // "On my phone" is whichever way their phone is reached: a
            // request naming it lands on the chat when no phone has the
            // app's notifications (see `phone_stand_in`).
            "phone"
            | "push"
            | "push notification"
            | "push notifications"
            | "phone notification"
            | "phone notifications"
            | "app" => Some(Channel::Push),
            "voice" | "voice mode" | "voice session" | "speech" | "aloud" | "out loud"
            | "spoken" => Some(Channel::Voice),
            "call" | "calls" | "ring" | "phone call" => Some(Channel::Call),
            "email" | "e mail" | "mail" => Some(Channel::Email),
            "brief" | "briefing" | "digest" | "later" => Some(Channel::Brief),
            _ => None,
        }
    }

    /// Whether reaching the person here interrupts them, and so counts
    /// against [`NoticeSettings::limit_per_hour`].
    pub fn interrupts(self) -> bool {
        matches!(
            self,
            Channel::Voice | Channel::Call | Channel::Chat | Channel::Panel | Channel::Push
        )
    }

    /// Whether this channel can carry `notice` at all, wherever the person
    /// is: the panel takes only a notice with answers to press -- a card
    /// with nothing on it is a notification, and the desktop has those.
    pub fn carries(self, notice: &Notice) -> bool {
        match self {
            Channel::Panel => !notice.answers.is_empty(),
            _ => true,
        }
    }
}

/// Where a notice stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum NoticeState {
    /// Told, or still to be told; an answer is still welcome.
    #[default]
    Open,
    /// The person answered it. See [`Notice::answer`].
    Answered,
    /// What it was about is over: the agent's question was answered in
    /// Paseo, the outage ended.
    Resolved,
    /// Its source took it back: nobody needs an answer any more.
    Withdrawn,
    /// Its deadline or expiry passed with no answer.
    Expired,
}

impl NoticeState {
    pub fn is_open(self) -> bool {
        self == NoticeState::Open
    }
}

/// One answer a notice takes: what a button says, and what the reply action
/// is handed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NoticeAnswer {
    pub label: String,
    pub value: String,
}

impl NoticeAnswer {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self { label: label.into(), value: value.into() }
    }
}

/// What kind of answer a helper's notice takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum HelperAsk {
    /// It wants permission to do something: allow or deny.
    Permission,
    /// It asked a question with options.
    Question,
    /// Nothing pending: any answer is words passed on to it.
    Words,
}

/// Where an answer to a notice goes. Data, not a closure, so it survives a
/// restart and can be shown.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Reply {
    /// Nothing to answer.
    #[default]
    None,
    /// A helper on a connection: answer its permission request or question,
    /// or pass the person's words on. `helper` is the service's own id for
    /// it; `request` the pending request's id, for a permission or question.
    Helper { connection: String, helper: String, ask: HelperAsk, request: Option<String> },
    /// Helpers that stopped when their service went down: carry on, start
    /// again, or leave them. Nothing happens without an answer.
    Recover { connection: String, helpers: Vec<String> },
    /// Carry on in a conversation: an answer is the person's next message
    /// there.
    Conversation { conversation: ConversationId },
    /// A turn about a job: an answer is a message about it.
    Job { job: JobId },
    /// A question a running turn is waiting on. Answered through its own
    /// path (the confirmation card, the chat's question); recorded here.
    Question { id: String },
}

impl Reply {
    pub fn is_none(&self) -> bool {
        matches!(self, Reply::None)
    }
}

/// One attempt to reach the person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NoticeDelivery {
    pub channel: Channel,
    pub at: Timestamp,
    pub ok: bool,
    /// What came of it, in a few words: "held for quiet hours", "no chat".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// How the person answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NoticeAnswered {
    pub value: String,
    pub by: Channel,
    pub at: Timestamp,
    /// What the reply action said came of it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outcome: String,
}

/// Something the assistant tells the person, or holds to tell them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub id: NoticeId,
    /// Which source it came from: a key of [`SOURCES`].
    pub source: String,
    /// What within the source it is about, for a standing request that
    /// names one: a helper's spoken name, a routine's name, a sender. Empty
    /// for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// Who or where it is from, short: "Paseo · brave chipmunk". Safe on a
    /// lock screen.
    pub title: String,
    /// The one line, in plain words, written to be heard as well as read.
    pub text: String,
    /// More, for "tell me more": the source's own words where it has them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    pub urgency: Urgency,
    /// The answers it takes. Empty for news.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<NoticeAnswer>,
    /// The answer Jatayu would pick, an index into `answers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<usize>,
    #[serde(default, skip_serializing_if = "Reply::is_none")]
    pub reply: Reply,
    /// Identity for something that can recur, so the newer notice replaces
    /// the older: `helpers:<connection>:<helper>:<request>`, `mail:<id>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The scope (`jatayu_service::ctx::Scope::as_str`) a reader must hold
    /// to be shown it: `mail` for a mail's notice. `None` means only a
    /// reader holding every scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// When somebody stops waiting for an answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline: Option<Timestamp>,
    /// When it stops mattering at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Timestamp>,
    #[serde(default)]
    pub state: NoticeState,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Every attempt to reach the person, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deliveries: Vec<NoticeDelivery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<NoticeAnswered>,
    /// The job it is about, if any: a chat message about the notice then
    /// carries on as a turn about the job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<JobId>,
    /// The conversation it belongs to, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<ConversationId>,
    /// Delivered by today's own path, which the router only records.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy: bool,
    /// Waiting for a later moment: a batch, the brief, the person's return.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// The person has looked at it in the interface.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seen: bool,
}

impl Notice {
    /// An open notice, made now.
    pub fn new(
        source: impl Into<String>,
        title: impl Into<String>,
        text: impl Into<String>,
        urgency: Urgency,
        now: Timestamp,
    ) -> Self {
        Self {
            id: NoticeId::new(),
            source: source.into(),
            about: String::new(),
            title: clip(title.into().trim(), 200),
            text: clip(text.into().trim(), MAX_TEXT_CHARS),
            detail: String::new(),
            urgency,
            answers: Vec::new(),
            recommended: None,
            reply: Reply::None,
            key: None,
            domain: None,
            deadline: None,
            expires_at: None,
            state: NoticeState::Open,
            created_at: now,
            updated_at: now,
            deliveries: Vec::new(),
            answer: None,
            job: None,
            conversation: None,
            legacy: false,
            held: false,
            seen: false,
        }
    }

    pub fn with_about(mut self, about: impl Into<String>) -> Self {
        self.about = clip(about.into().trim(), 200);
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = clip(detail.into().trim(), MAX_DETAIL_CHARS);
        self
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn with_domain(mut self, domain: Option<&str>) -> Self {
        self.domain = domain.map(str::to_string);
        self
    }

    /// The answers it takes, and which Jatayu would pick.
    pub fn with_answers(mut self, answers: Vec<NoticeAnswer>, recommended: Option<usize>) -> Self {
        self.recommended = recommended.filter(|i| *i < answers.len());
        self.answers = answers;
        self
    }

    pub fn with_reply(mut self, reply: Reply) -> Self {
        self.reply = reply;
        self
    }

    pub fn with_job(mut self, job: Option<JobId>) -> Self {
        self.job = job;
        self
    }

    pub fn with_conversation(mut self, conversation: Option<ConversationId>) -> Self {
        self.conversation = conversation;
        self
    }

    pub fn with_deadline(mut self, deadline: Option<Timestamp>) -> Self {
        self.deadline = deadline;
        self
    }

    pub fn is_open(&self) -> bool {
        self.state.is_open()
    }

    /// Open and asking for an answer: what "what needs me?" lists. One with
    /// answers to pick from, or one that matters that much (high or
    /// critical).
    ///
    /// Except a plain desktop notification today's path already showed
    /// (legacy, with nowhere for an answer to go): a calendar reminder or a
    /// medication's is high by its source's default and is never settled
    /// by anyone, so counting it would leave every one of them in "needs
    /// you" for good. A legacy notice that takes an answer -- a question a
    /// turn waits on -- still counts.
    pub fn needs_answer(&self) -> bool {
        if !self.is_open() {
            return false;
        }
        if !self.answers.is_empty() {
            return true;
        }
        self.urgency >= Urgency::High && !(self.legacy && self.reply.is_none())
    }

    /// The answer Jatayu would pick, if it has one.
    pub fn recommended_answer(&self) -> Option<&NoticeAnswer> {
        self.recommended.and_then(|i| self.answers.get(i))
    }

    /// Find one of its answers by what somebody said or pressed: a label or
    /// a value, ignoring case and punctuation.
    pub fn answer_named(&self, said: &str) -> Option<&NoticeAnswer> {
        let said = normalize_words(said);
        if said.is_empty() {
            return None;
        }
        self.answers
            .iter()
            .find(|a| normalize_words(&a.label) == said || normalize_words(&a.value) == said)
    }

    /// Record an attempt to reach the person.
    pub fn delivered(
        &mut self,
        channel: Channel,
        ok: bool,
        detail: impl Into<String>,
        at: Timestamp,
    ) {
        self.deliveries.push(NoticeDelivery { channel, at, ok, detail: detail.into() });
        self.updated_at = at;
    }

    /// Whether it has reached the person anywhere that counts as telling
    /// them (a thread line does not).
    pub fn reached(&self) -> bool {
        self.deliveries
            .iter()
            .any(|d| d.ok && d.channel != Channel::Thread && d.channel != Channel::Brief)
    }
}

// ── The log ──────────────────────────────────────────────────────────────

/// Every notice the router has seen lately, newest last. The state half of
/// the notices row.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NoticeLog {
    #[serde(default)]
    pub notices: Vec<Notice>,
}

impl NoticeLog {
    /// Add `notice`. An open notice with the same key is replaced by it: the
    /// older one is marked resolved, no longer held for a batch, and keeps
    /// its history. The same notice pushed again (by id) takes its own place
    /// rather than a second one: the log the vault had and the one recorded
    /// since an unlock are merged this way.
    ///
    /// Keeps at most [`MAX_NOTICES_KEPT`]. The oldest that no longer asks
    /// for an answer go first, so a question still waiting is not pushed
    /// out by a busy day's mail; only a log of nothing but such questions
    /// drops its oldest.
    pub fn push(&mut self, notice: Notice) {
        if let Some(key) = notice.key.as_deref() {
            for older in self.notices.iter_mut() {
                if older.is_open() && older.key.as_deref() == Some(key) && older.id != notice.id {
                    older.state = NoticeState::Resolved;
                    older.held = false;
                    older.updated_at = notice.created_at;
                }
            }
        }
        match self.notices.iter_mut().find(|n| n.id == notice.id) {
            Some(same) => *same = notice,
            None => self.notices.push(notice),
        }
        while self.notices.len() > MAX_NOTICES_KEPT {
            let drop = self.notices.iter().position(|n| !n.needs_answer()).unwrap_or(0);
            self.notices.remove(drop);
        }
    }

    pub fn get(&self, id: NoticeId) -> Option<&Notice> {
        self.notices.iter().find(|n| n.id == id)
    }

    pub fn get_mut(&mut self, id: NoticeId) -> Option<&mut Notice> {
        self.notices.iter_mut().find(|n| n.id == id)
    }

    /// The newest open notice with `key`.
    pub fn open_with_key(&self, key: &str) -> Option<&Notice> {
        self.notices.iter().rev().find(|n| n.is_open() && n.key.as_deref() == Some(key))
    }

    pub fn open_with_key_mut(&mut self, key: &str) -> Option<&mut Notice> {
        self.notices.iter_mut().rev().find(|n| n.is_open() && n.key.as_deref() == Some(key))
    }

    /// Open notices asking for an answer, most urgent first, then newest.
    pub fn needing_answer(&self) -> Vec<&Notice> {
        let mut out: Vec<&Notice> = self.notices.iter().filter(|n| n.needs_answer()).collect();
        out.sort_by(|a, b| b.urgency.cmp(&a.urgency).then(b.created_at.cmp(&a.created_at)));
        out
    }

    /// Mark open notices whose deadline or expiry has passed as expired, and
    /// no longer held: a batch sent later must not carry what stopped
    /// mattering. Answers how many changed.
    pub fn expire(&mut self, now: Timestamp) -> usize {
        let mut changed = 0;
        for n in self.notices.iter_mut().filter(|n| n.is_open()) {
            let past =
                n.deadline.is_some_and(|d| d <= now) || n.expires_at.is_some_and(|e| e <= now);
            if past {
                n.state = NoticeState::Expired;
                n.held = false;
                n.updated_at = now;
                changed += 1;
            }
        }
        changed
    }
}

// ── The person's half ────────────────────────────────────────────────────

/// When a standing request ends on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Until {
    /// Until the person says stop.
    Stop,
    /// Until the end of their day: the start of their night (quiet hours,
    /// or 22:00 when those are off). The moment is worked out when the
    /// request is made and kept in [`StandingRequest::ends_at`]; see
    /// [`end_of_day`].
    EndOfDay,
    /// Until the voice session open when it was made ends. With none open,
    /// ends at once.
    VoiceEnds,
    /// Until they are back at their desk.
    BackAtDesk,
    /// Until a time.
    At { at: Timestamp },
}

impl Until {
    /// "until you end voice mode", for saying it back. A time is said on
    /// the person's clock in `zone`, against `now`: "until 23:00" today,
    /// "until tomorrow 09:00", "until Fri 4 Dec, 09:00" further off.
    pub fn in_words_for(&self, zone: &TimeZone, now: Timestamp) -> String {
        match self {
            Until::At { at } => format!("until {}", clock_words(*at, zone, now)),
            other => other.in_words(),
        }
    }

    /// [`Until::in_words_for`] for a caller with no zone at hand: a time is
    /// said in UTC with its day ("until Thu 3 Dec, 23:00 UTC") -- readable,
    /// never the stored timestamp, but not on the person's clock. Anything
    /// the person hears should come from [`Until::in_words_for`].
    pub fn in_words(&self) -> String {
        match self {
            Until::Stop => "until you tell me to stop".into(),
            Until::EndOfDay => "until the end of your day".into(),
            Until::VoiceEnds => "until you end voice mode".into(),
            Until::BackAtDesk => "until you're back at your desk".into(),
            Until::At { at } => {
                format!("until {} UTC", at.to_zoned(TimeZone::UTC).strftime("%a %-d %b, %H:%M"))
            }
        }
    }
}

/// When `at` is on the person's clock in `zone`, said against `now`:
/// "23:00" today, "tomorrow 09:00", else the day as well ("Fri 4 Dec,
/// 09:00", with the year when it is not this one) -- the words the notices
/// tools use for a time.
fn clock_words(at: Timestamp, zone: &TimeZone, now: Timestamp) -> String {
    let local = at.to_zoned(zone.clone());
    let today = now.to_zoned(zone.clone()).date();
    let time = local.strftime("%H:%M").to_string();
    if local.date() == today {
        time
    } else if today.tomorrow().is_ok_and(|d| d == local.date()) {
        format!("tomorrow {time}")
    } else if local.year() == today.year() {
        local.strftime("%a %-d %b, %H:%M").to_string()
    } else {
        local.strftime("%a %-d %b %Y, %H:%M").to_string()
    }
}

/// Something the person asked for that keeps holding: "keep me informed
/// about Paseo agents by voice until voice mode ends".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct StandingRequest {
    /// A UUID, as a string.
    pub id: String,
    /// A key of [`SOURCES`]; `"*"` for every source.
    pub source: String,
    /// Narrower than the source: a helper's name, a sender. Matched as words
    /// within the notice's [`Notice::about`]. Empty for all of it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// Where to reach them; `None` lets the router choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<Channel>,
    /// Raise or lower how much the source matters while this holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urgency: Option<Urgency>,
    pub until: Until,
    /// For [`Until::EndOfDay`]: the moment that day ends, resolved from the
    /// person's night when the request was made ([`end_of_day`]). Kept so
    /// the list can say when, and so a later change to quiet hours does not
    /// stretch or cut short a request made before it. `None` for every
    /// other `until`, and for an end-of-day request saved before this was
    /// kept, which falls back to [`PersonNow::end_of_day`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<Timestamp>,
    /// What the person said, as they said it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub said: String,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Timestamp>,
    /// Why it ended: "voice mode ended", "you asked me to stop".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ended_why: String,
}

impl StandingRequest {
    pub fn new(
        source: impl Into<String>,
        about: impl Into<String>,
        channel: Option<Channel>,
        urgency: Option<Urgency>,
        until: Until,
        said: impl Into<String>,
        now: Timestamp,
    ) -> Self {
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            source: source.into().trim().to_string(),
            about: clip(about.into().trim(), 200),
            channel,
            urgency,
            until,
            ends_at: None,
            said: clip(said.into().trim(), 500),
            created_at: now,
            ended_at: None,
            ended_why: String::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.ended_at.is_none()
    }

    pub fn end(&mut self, why: impl Into<String>, now: Timestamp) {
        if self.ended_at.is_none() {
            self.ended_at = Some(now);
            self.ended_why = why.into();
        }
    }

    /// "Paseo agents, by voice, until you end voice mode": for saying it
    /// back and for the list, with a time on the person's clock in `zone`
    /// ([`Until::in_words_for`]).
    pub fn in_words_for(&self, zone: &TimeZone, now: Timestamp) -> String {
        self.words_until(self.until.in_words_for(zone, now))
    }

    /// [`StandingRequest::in_words_for`] for a caller with no zone at hand:
    /// a time is said in UTC ([`Until::in_words`]). Anything the person
    /// hears or reads should come from [`StandingRequest::in_words_for`].
    pub fn in_words(&self) -> String {
        self.words_until(self.until.in_words())
    }

    /// What and how, then `until` as already put in words.
    fn words_until(&self, until: String) -> String {
        let what = match source(&self.source) {
            Some(info) if self.about.is_empty() => info.name.to_string(),
            Some(info) => format!("{} ({})", info.name, self.about),
            None if self.source == "*" => "everything".to_string(),
            None => self.source.clone(),
        };
        let how = match self.channel {
            Some(Channel::Voice) => "by voice".to_string(),
            Some(Channel::Chat) => "in your chat".to_string(),
            Some(Channel::Call) => "by calling you".to_string(),
            Some(Channel::Desktop) => "on the desktop".to_string(),
            Some(Channel::Panel) => "on the panel".to_string(),
            Some(Channel::Email) => "by email".to_string(),
            Some(Channel::Brief) => "in your brief".to_string(),
            Some(Channel::Thread) => "in the thread".to_string(),
            Some(Channel::Push) => "on your phone".to_string(),
            None => "wherever you are".to_string(),
        };
        format!("{what}, {how}, {until}")
    }
}

/// The person is away: "I'm out until 3".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Away {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub said: String,
    pub since: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
}

/// The person's choice for one source, at any time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SourcePref {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urgency: Option<Urgency>,
    /// Where it should reach them when the router chooses; `None` = auto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<Channel>,
    /// The router adds nothing for this source (today's own delivery still
    /// happens).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
}

/// The person's half of the notices row: what they asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct NoticeSettings {
    #[serde(default)]
    pub standing: Vec<StandingRequest>,
    #[serde(default)]
    pub prefs: Vec<SourcePref>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<Away>,
    /// Interruptions an hour the router may make on its own account before
    /// it batches what is not urgent. Zero: no limit.
    #[serde(default = "default_limit")]
    pub limit_per_hour: u32,
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT_PER_HOUR
}

impl Default for NoticeSettings {
    fn default() -> Self {
        Self {
            standing: Vec::new(),
            prefs: Vec::new(),
            away: None,
            limit_per_hour: DEFAULT_LIMIT_PER_HOUR,
        }
    }
}

impl NoticeSettings {
    /// The standing requests that still hold, newest first.
    pub fn active(&self) -> Vec<&StandingRequest> {
        let mut out: Vec<&StandingRequest> =
            self.standing.iter().filter(|r| r.is_active()).collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.created_at));
        out
    }

    /// Add `request`, keeping at most [`MAX_STANDING`] (ended ones go first,
    /// oldest first).
    pub fn add(&mut self, request: StandingRequest) {
        self.standing.push(request);
        while self.standing.len() > MAX_STANDING {
            match self.standing.iter().position(|r| !r.is_active()) {
                Some(i) => {
                    self.standing.remove(i);
                }
                None => {
                    self.standing.remove(0);
                }
            }
        }
    }

    pub fn pref(&self, source: &str) -> Option<&SourcePref> {
        self.prefs.iter().find(|p| p.source == source)
    }

    pub fn is_away(&self, now: Timestamp) -> bool {
        self.away.as_ref().is_some_and(|a| a.until.is_none_or(|u| now < u))
    }
}

// ── Sources ──────────────────────────────────────────────────────────────

/// One kind of thing that has something to tell the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub key: &'static str,
    /// What the person calls it: "Coding agents".
    pub name: &'static str,
    /// How much it matters by default.
    pub urgency: Urgency,
    /// One line on what it tells them.
    pub about: &'static str,
    /// Feedback on the person's own action, never routed anywhere else.
    pub own_action: bool,
}

/// Every source, in the order the interface lists them.
pub const SOURCES: &[SourceInfo] = &[
    SourceInfo {
        key: "helpers",
        name: "Agents and helpers",
        urgency: Urgency::Normal,
        about: "Coding agents and other helpers on your connections: when one finishes, fails or needs you.",
        own_action: false,
    },
    SourceInfo {
        key: "questions",
        name: "Questions for you",
        urgency: Urgency::High,
        about: "What the assistant needs you to approve or answer before it can go on.",
        own_action: false,
    },
    SourceInfo {
        key: "jobs",
        name: "Background work",
        urgency: Urgency::Normal,
        about: "Watches, projects and research the assistant is doing for you.",
        own_action: false,
    },
    SourceInfo {
        key: "routines",
        name: "Routines and briefs",
        urgency: Urgency::Normal,
        about: "What your routines and briefs found or made.",
        own_action: false,
    },
    SourceInfo {
        key: "assistant",
        name: "The assistant",
        urgency: Urgency::Normal,
        about: "When the assistant reaches out on its own.",
        own_action: false,
    },
    SourceInfo {
        key: "mail",
        name: "Mail",
        urgency: Urgency::Normal,
        about: "New mail worth telling you about.",
        own_action: false,
    },
    SourceInfo {
        key: "mail-waiting",
        name: "Replies you were waiting for",
        urgency: Urgency::High,
        about: "A reply on a thread you were waiting on.",
        own_action: false,
    },
    SourceInfo {
        key: "calendar",
        name: "Calendar",
        urgency: Urgency::High,
        about: "Events about to start, and new invitations.",
        own_action: false,
    },
    SourceInfo {
        key: "reminders",
        name: "Reminders",
        urgency: Urgency::High,
        about: "Reminders you set on tasks, and deadlines coming up.",
        own_action: false,
    },
    SourceInfo {
        key: "health",
        name: "Health",
        urgency: Urgency::Critical,
        about: "Medication and other health reminders.",
        own_action: false,
    },
    SourceInfo {
        key: "meetings",
        name: "Meetings",
        urgency: Urgency::Normal,
        about: "Notes and action items from your meetings.",
        own_action: false,
    },
    SourceInfo {
        key: "money",
        name: "Money",
        urgency: Urgency::Low,
        about: "Bank links and accounts.",
        own_action: false,
    },
    SourceInfo {
        key: "feed",
        name: "Feed",
        urgency: Urgency::Low,
        about: "Your Feed's sources and episodes.",
        own_action: false,
    },
    SourceInfo {
        key: "sync",
        name: "Sync and connections",
        urgency: Urgency::Low,
        about: "Mail, calendars, chat links, the server and your phone's health data when they stop or come back.",
        own_action: false,
    },
    SourceInfo {
        key: "backup",
        name: "Backups",
        urgency: Urgency::Low,
        about: "Backups that failed or work again.",
        own_action: false,
    },
    SourceInfo {
        key: "app",
        name: "What you just did",
        urgency: Urgency::Low,
        about: "Feedback on something you did yourself, like a file imported.",
        own_action: true,
    },
    SourceInfo {
        key: "other",
        name: "Everything else",
        urgency: Urgency::Normal,
        about: "Anything not listed above.",
        own_action: false,
    },
];

/// The source with `key`.
pub fn source(key: &str) -> Option<&'static SourceInfo> {
    SOURCES.iter().find(|s| s.key == key)
}

/// The source a desktop notification came from, read from its key's prefix
/// -- the part before the first `:`, or the whole key when it has none --
/// and, failing that, its domain (a scope name). `"other"` when neither
/// says.
///
/// Today's notifications were never tagged with a source, so this table is
/// how the router tells them apart. Every key the service and the shells
/// set today, where, and the source it is read as. Some keys are shared by
/// two call sites on purpose (a failure and its recovery, a retry and the
/// final word): the newer replaces the older, and both are the same source.
///
/// | Key | Set by | Source |
/// |---|---|---|
/// | `mail:{message}` | one new mail (`arrivals`) | mail |
/// | `mail-new:{account}:{message}` | several new mails (`arrivals`) | mail |
/// | `mail-send:{draft}` | not sent yet / not sent (`mail::outbox`) | mail |
/// | `mail-deadline:{task}` | a deadline found in a mail (`mail::deadlines`) | reminders |
/// | `event-new:{calendar}:{uid}` | a new event after a sync (`arrivals`) | calendar |
/// | `calendar-new:{calendar}` | several new events (`arrivals`) | calendar |
/// | `event-soon:{calendar}:{uid}`, `event-soon:several` | events about to start (`arrivals`) | calendar |
/// | `reminder:{task}` | a task's reminder (`reminders`) | reminders |
/// | `deadline:{task}` | a time-sensitive task (`deadlines`) | reminders |
/// | `timer:{id}` | a timer, should one come this way (the desktop's own alarm uses it) | reminders |
/// | `dose:{medication}:{due}` | a medication due (`health::reminders`) | health |
/// | `health-stale:{source}:{when}` | the phone stopped sending health data (`health::reminders`) | sync |
/// | `account:{id}:sign-in`, `account:{id}:mail` | sign in again, mail not syncing / syncing again (`trouble`) | sync |
/// | `feed:{calendar}`, `calendars:{account}` | calendars not refreshing (`domains::calendars`; a calendar *feed*, not the Feed app) | sync |
/// | `chat-untrusted:{link}:{device}` | an untrusted Matrix device (`chat`) | sync |
/// | `remote:unreachable`, `remote:restarted` | the server out of reach / restarted (the desktop's `remote`) | sync |
/// | `job:{job}` | research or a project ready, the assistant's task done or failed (`jobs`, `jobs::task`) | jobs |
/// | `update:{job or from}` | a job's or a watch's update nobody heard (`reach`) | jobs |
/// | `routine:{id}`, `routine:{id}:{subject}` | a routine ready or failed (`scheduler`) | routines |
/// | `meeting:{recording}` | meeting notes ready (`meeting::pipeline`) | meetings |
/// | `meeting-expiry:{recording}` | a failed recording about to be deleted (`meeting::spool`) | meetings |
/// | `money:{link}` | a bank link failed or needs signing in (`money::refresh`) | money |
/// | `news:{source}` | a Feed source failed or paused (`news::refresh`) | feed |
/// | `backup` | backups failing / working again (`backup::task`) | backup |
/// | `helpers:{connection}:…` | a followed helper (`jobs::follow`) | helpers |
/// | `question:…`, `ask:…`, `confirm:…` | a question a turn waits on | questions |
/// | `contact:…` | the assistant reaching out on its own | assistant |
/// | none, domain `files` | files that could not be added (`domains::files`) | app |
/// | none, domain `meetings` | a recording stopped (the desktop's `capture`) | meetings |
/// | none, no domain | a timer rang with no desk to ring (`jatayu-server`) | other |
///
/// The router's own desktop notices (`notice:{id}`) are deliberately not
/// listed: they are a notice already in the log, delivered, and must not
/// be read back in as a new one.
pub fn source_for_key(key: Option<&str>, domain: Option<&str>) -> &'static str {
    let key = key.unwrap_or("").trim();
    let prefix = key.split(':').next().unwrap_or("");
    let by_key = match prefix {
        "mail" | "mail-new" | "mail-send" => Some("mail"),
        "mail-deadline" | "reminder" | "deadline" | "timer" => Some("reminders"),
        "event-new" | "calendar-new" | "event-soon" => Some("calendar"),
        "dose" => Some("health"),
        "health-stale" | "account" | "feed" | "calendars" | "chat-untrusted" | "remote" => {
            Some("sync")
        }
        "job" | "update" => Some("jobs"),
        "routine" => Some("routines"),
        "meeting" | "meeting-expiry" => Some("meetings"),
        "money" => Some("money"),
        "news" => Some("feed"),
        "backup" => Some("backup"),
        "helpers" => Some("helpers"),
        "question" | "questions" | "ask" | "confirm" => Some("questions"),
        "contact" => Some("assistant"),
        _ => None,
    };
    if let Some(found) = by_key {
        return found;
    }
    match domain.unwrap_or("") {
        "mail" => "mail",
        "accounts" => "sync",
        "calendars" => "calendar",
        "tasks" => "reminders",
        "health" => "health",
        "agent" => "jobs",
        "meetings" => "meetings",
        "money" => "money",
        "news" => "feed",
        "files" => "app",
        _ => "other",
    }
}

/// The app a desktop notification is about, by its key and its domain as
/// [`source_for_key`] reads them -- an interface section id, as
/// [`crate::agent::tools::Domain::app`] names apps -- or `None` for one about
/// no app in particular (a job, a routine, a backup, a sync failure, a
/// timer). A notification about an app the person switched off is not shown:
/// it would bring back what they put away.
pub fn app_for_key(key: Option<&str>, domain: Option<&str>) -> Option<&'static str> {
    let key = key.unwrap_or("").trim();
    let by_key = match key.split(':').next().unwrap_or("") {
        "mail" | "mail-new" | "mail-deadline" => Some("mail"),
        "reminder" | "deadline" => Some("todo"),
        "event-new" | "calendar-new" | "event-soon" => Some("calendar"),
        "dose" | "health-stale" => Some("health"),
        "meeting" | "meeting-expiry" => Some("notes"),
        "money" => Some("money"),
        "news" | "feed" => Some("feed"),
        // About no one app: a timer, an account or a feed that will not
        // sync, a job, a routine, a backup, a question, the router's own --
        // and a message already sent that did not go, which the outbox still
        // sends with Mail switched off, so the person must still hear of it.
        "mail-send" | "timer" | "account" | "calendars" | "chat-untrusted" | "remote" | "job"
        | "update" | "routine" | "backup" | "helpers" | "question" | "questions" | "ask"
        | "confirm" | "contact" | "notice" => return None,
        _ => None,
    };
    if by_key.is_some() {
        return by_key;
    }
    match domain.unwrap_or("") {
        "mail" => Some("mail"),
        "calendars" => Some("calendar"),
        "tasks" => Some("todo"),
        "health" => Some("health"),
        "meetings" => Some("notes"),
        "money" => Some("money"),
        "news" => Some("feed"),
        "files" => Some("files"),
        _ => None,
    }
}

/// How much `source` matters now: the person's own choice, else the
/// source's default.
pub fn urgency_for(source_key: &str, settings: &NoticeSettings) -> Urgency {
    settings
        .pref(source_key)
        .and_then(|p| p.urgency)
        .or_else(|| source(source_key).map(|s| s.urgency))
        .unwrap_or_default()
}

// ── The person, now ──────────────────────────────────────────────────────

/// Where the person is, as far as the router can tell. Built by the service
/// from the desk, the voice sessions and the chat links.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PersonNow {
    pub now: Timestamp,
    /// Using this computer: active lately, screen unlocked.
    pub at_desk: bool,
    /// A voice session is open, at the computer or on a call.
    pub voice_open: bool,
    /// Their chat on the phone can be reached.
    pub chat_ready: bool,
    /// A phone (or a browser) of theirs has the web app's notifications
    /// turned on: [`Channel::Push`] reaches it, and a call can ring it.
    #[serde(default)]
    pub phone: bool,
    /// They are using Jatayu on a phone or in a browser right now -- it was
    /// touched in the last couple of minutes -- so what reaches the desktop
    /// is already on the screen in their hand, and is not pushed as well.
    #[serde(default)]
    pub on_phone: bool,
    /// A card can be put on the panel: a desktop is there to ask its
    /// question. Without one -- a headless server, no desktop paired -- a
    /// notice with answers goes to the desktop or the chat instead.
    #[serde(default)]
    pub panel: bool,
    /// Inside their quiet hours (or night).
    pub quiet: bool,
    /// A call is allowed now.
    pub calls_allowed: bool,
    /// In a calendar event.
    pub in_event: bool,
    /// When their day ends: the start of tonight's night, as [`tonight`]
    /// reckons it -- the night they are in, or else the next one. An
    /// end-of-day request without its own [`StandingRequest::ends_at`]
    /// ends once `now` reaches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_of_day: Option<Timestamp>,
}

impl PersonNow {
    /// Nobody anywhere: what a test or a headless server starts from.
    pub fn nowhere(now: Timestamp) -> Self {
        Self {
            now,
            at_desk: false,
            voice_open: false,
            chat_ready: false,
            phone: false,
            on_phone: false,
            panel: false,
            quiet: false,
            calls_allowed: false,
            in_event: false,
            end_of_day: None,
        }
    }

    /// Whether `channel` can reach them now. The panel only when there is
    /// one to put a card on; email never, since nothing sends a notice by
    /// mail yet (`notices::channels` refuses it).
    pub fn can_use(&self, channel: Channel) -> bool {
        match channel {
            Channel::Voice => self.voice_open,
            Channel::Chat => self.chat_ready,
            Channel::Push => self.phone,
            Channel::Call => (self.chat_ready || self.phone) && self.calls_allowed && !self.quiet,
            Channel::Panel => self.panel,
            Channel::Desktop | Channel::Thread | Channel::Brief => true,
            Channel::Email => false,
        }
    }
}

// ── The person's day ─────────────────────────────────────────────────────

/// When the person's day ends, for an "until the end of your day" made at
/// `now`: the start of their next night at or after `now`, in their zone.
/// Their night is [`crate::agent::AgentSettings::night`] -- quiet hours'
/// start, or 22:00 while those are off. Made inside a night (late, or
/// after midnight), it is the start of the *next* night: a request made at
/// 23:00 holds through tomorrow, not for no time at all.
///
/// Quiet hours whose start equals their end, or that cannot be read, are
/// no night at all; the day then ends at 22:00 as it does with them off.
/// `None` only when the moment cannot be put on the clock in their zone.
pub fn end_of_day(settings: &crate::agent::AgentSettings, now: Timestamp) -> Option<Timestamp> {
    let (night, start) = night_of(settings);
    let local = now.to_zoned(settings.zone());
    let from = night.ends_after(&local).unwrap_or(local);
    next_start(&from, start)
}

/// The start of the night that closes the person's present day: the night
/// they are in now (begun this evening, or last evening when it is after
/// midnight), or else the next one. What [`PersonNow::end_of_day`] holds,
/// so an end-of-day request with no [`StandingRequest::ends_at`] ends the
/// moment the night begins -- unlike [`end_of_day`], this does not move on
/// to tomorrow's night once tonight's has started.
pub fn tonight(settings: &crate::agent::AgentSettings, now: Timestamp) -> Option<Timestamp> {
    let (night, start) = night_of(settings);
    let local = now.to_zoned(settings.zone());
    if !night.contains(&local) {
        return next_start(&local, start);
    }
    let day = if local.time() >= start { local.date() } else { local.date().yesterday().ok()? };
    Some(day.to_datetime(start).to_zoned(local.time_zone().clone()).ok()?.timestamp())
}

/// The person's night as [`end_of_day`] and [`tonight`] reckon it, with its
/// start: their night when it is a real span, else 22:00 to 07:00.
fn night_of(
    settings: &crate::agent::AgentSettings,
) -> (crate::agent::QuietHours, jiff::civil::Time) {
    let night = settings.night();
    let start = crate::agent::parse_clock(&night.start);
    let end = crate::agent::parse_clock(&night.end);
    match (start, end) {
        (Some(start), Some(end)) if start != end => {
            (crate::agent::QuietHours { enabled: true, ..night }, start)
        }
        _ => {
            let fallback = crate::agent::QuietHours { enabled: true, ..Default::default() };
            let start = crate::agent::parse_clock(&fallback.start)
                .unwrap_or_else(|| jiff::civil::time(22, 0, 0, 0));
            (fallback, start)
        }
    }
}

/// The first `start` o'clock at or after `from`, in `from`'s zone.
fn next_start(from: &jiff::Zoned, start: jiff::civil::Time) -> Option<Timestamp> {
    let zone = from.time_zone().clone();
    let today = from.date().to_datetime(start).to_zoned(zone.clone()).ok()?;
    if today >= *from {
        return Some(today.timestamp());
    }
    let tomorrow = from.date().tomorrow().ok()?;
    Some(tomorrow.to_datetime(start).to_zoned(zone).ok()?.timestamp())
}

// ── The router's rules ───────────────────────────────────────────────────

/// What the router holds a notice for, when not now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hold {
    /// Not held.
    #[default]
    No,
    /// Sent with others as one, at the next [`BATCH_EVERY`].
    Batch,
    /// Kept for the brief and "while you were out".
    Brief,
    /// Said once quiet hours end. [`plan`] no longer holds anything this
    /// way -- in quiet hours what is not critical goes to the chat or the
    /// desktop at once, so a request that ends before morning loses
    /// nothing -- but the router may still use it for its own reasons.
    QuietEnds,
}

/// What the router does with one notice.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Channels to use now, besides any legacy path that already delivered
    /// it. Empty: nothing more now.
    pub channels: Vec<Channel>,
    pub hold: Hold,
    /// Try the next channel after [`ESCALATE_AFTER`] with no answer.
    pub escalate: bool,
    /// Why, in a few words, for the log.
    pub why: String,
}

/// The standing request that decides how a notice from `source` about
/// `about` reaches the person: an active one naming this source (or every
/// source), the more specific first, then the newest.
///
/// Specific means: one whose `about` is found, as whole words, in the
/// notice's `about` beats one with no `about`; and between two otherwise
/// alike, one naming this source beats one for every source (`*`). A
/// request's `about` of only punctuation counts as none. A request whose
/// `about` is not found does not match at all.
pub fn matching_request<'a>(
    settings: &'a NoticeSettings,
    source_key: &str,
    about: &str,
) -> Option<&'a StandingRequest> {
    best_request(settings, source_key, about, true)
}

/// [`matching_request`] among the requests that name `source_key` itself,
/// leaving out those for every source: what may override the person's
/// mute on that source.
pub fn matching_named_request<'a>(
    settings: &'a NoticeSettings,
    source_key: &str,
    about: &str,
) -> Option<&'a StandingRequest> {
    best_request(settings, source_key, about, false)
}

/// The best active request for `source_key` and `about`, as
/// [`matching_request`] ranks them; `everything` says whether a request for
/// every source (`*`) may be among them.
fn best_request<'a>(
    settings: &'a NoticeSettings,
    source_key: &str,
    about: &str,
    everything: bool,
) -> Option<&'a StandingRequest> {
    let about_words = normalize_words(about);
    let mut best: Option<(&StandingRequest, u8)> = None;
    for r in settings.standing.iter().filter(|r| r.is_active()) {
        let named = r.source == source_key;
        if !named && !(everything && r.source == "*") {
            continue;
        }
        let wanted = normalize_words(&r.about);
        let about_score = if wanted.is_empty() {
            0
        } else if contains_words(&about_words, &wanted) {
            2
        } else {
            continue;
        };
        let specificity = about_score + u8::from(named);
        let better = match best {
            None => true,
            Some((b, s)) => specificity > s || (specificity == s && r.created_at > b.created_at),
        };
        if better {
            best = Some((r, specificity));
        }
    }
    best.map(|(r, _)| r)
}

/// Whether `request` has ended now, and why. `voice_was_open` says whether a
/// voice session was open when the request was made (a "until voice mode
/// ends" made with none open ends at once); `was_away` whether the person
/// was away from the desk since it was made.
///
/// An end-of-day request ends at its own [`StandingRequest::ends_at`] when
/// it has one; one saved without it ends when `now` reaches the person's
/// [`PersonNow::end_of_day`], provided it was made before that moment (one
/// made inside tonight's night waits for tomorrow's).
pub fn request_ends(
    request: &StandingRequest,
    person: &PersonNow,
    voice_was_open: bool,
    was_away: bool,
) -> Option<&'static str> {
    if !request.is_active() {
        return None;
    }
    match &request.until {
        Until::Stop => None,
        Until::EndOfDay => match request.ends_at {
            Some(end) => (person.now >= end).then_some("your day ended"),
            None => person
                .end_of_day
                .filter(|end| person.now >= *end && request.created_at < *end)
                .map(|_| "your day ended"),
        },
        Until::VoiceEnds => (!person.voice_open || !voice_was_open).then_some("voice mode ended"),
        Until::BackAtDesk => (was_away && person.at_desk).then_some("you're back at your desk"),
        Until::At { at } => (person.now >= *at).then_some("its time came"),
    }
}

/// The channel the router picks for a notice it delivers itself, with
/// nothing more specific asked for: a voice session when one is open (and
/// it is not quiet hours), the desk when they are at it, their phone when
/// it can be reached, the desktop otherwise. On the desk, a notice with
/// answers goes on the panel, where they are buttons -- when there is a
/// panel to put it on ([`PersonNow::panel`]); with none, the desktop.
///
/// "Their phone" is [`phone_channel`]: a notification from the web app on
/// it when one has them turned on, otherwise their chat.
pub fn auto_channel(notice: &Notice, person: &PersonNow, away: bool) -> Channel {
    if person.voice_open && !person.quiet {
        return Channel::Voice;
    }
    let on_the_desk = if person.can_use(Channel::Panel) && Channel::Panel.carries(notice) {
        Channel::Panel
    } else {
        Channel::Desktop
    };
    if person.at_desk && !away {
        return on_the_desk;
    }
    phone_channel(notice, person).unwrap_or(on_the_desk)
}

/// The way to the person's phone for `notice`, if there is one: a push
/// notification when a phone has the web app's notifications turned on,
/// else their chat. A notice with answers prefers the chat when both can
/// reach them, since a reply there is its answer; a notification only
/// opens the app.
pub fn phone_channel(notice: &Notice, person: &PersonNow) -> Option<Channel> {
    match (person.phone, person.chat_ready) {
        (true, true) if !notice.answers.is_empty() => Some(Channel::Chat),
        (true, _) => Some(Channel::Push),
        (false, true) => Some(Channel::Chat),
        (false, false) => None,
    }
}

/// The other way to the same phone, for a channel named that cannot reach
/// them now: "on my phone" asked for a push with no phone set up for one
/// lands in the chat, and the chat asked for with no chat running lands as a
/// push. `None` when neither can.
fn phone_stand_in(channel: Channel, person: &PersonNow) -> Option<Channel> {
    match channel {
        Channel::Push if !person.phone && person.chat_ready => Some(Channel::Chat),
        Channel::Chat if !person.chat_ready && person.phone => Some(Channel::Push),
        _ => None,
    }
}

/// Whether `channel` can reach the person now with `notice`, this urgent:
/// it is open to them, it can carry this notice ([`Channel::carries`]), and
/// in quiet hours it is not aloud (a voice session, a call) unless the
/// notice is critical.
fn usable(channel: Channel, notice: &Notice, person: &PersonNow, urgency: Urgency) -> bool {
    let aloud = matches!(channel, Channel::Voice | Channel::Call);
    person.can_use(channel)
        && channel.carries(notice)
        && !(person.quiet && aloud && urgency < Urgency::Critical)
}

/// The channel the router picks by itself: [`auto_channel`], except that a
/// critical notice is still said in an open voice session in quiet hours.
fn choose(notice: &Notice, person: &PersonNow, away: bool, urgency: Urgency) -> Channel {
    if urgency == Urgency::Critical && person.voice_open {
        return Channel::Voice;
    }
    auto_channel(notice, person, away)
}

/// What the router does with `notice`.
///
/// `legacy` is where today's own path already delivered it (empty for a
/// notice from a new source, which the router delivers itself).
/// `interruptions` is how many times the router interrupted the person in
/// the last hour.
///
/// How much it matters is the matching standing request's urgency, else the
/// person's choice for its source ([`SourcePref::urgency`]), else its own.
/// A channel "can be used" when it is open to them now, can carry this
/// notice (the panel only one with answers, and only when there is a panel;
/// email not at all yet) and, in quiet hours, is not aloud (voice, a call)
/// unless the notice is critical.
///
/// The rules, in order:
/// 1. A source's own-action feedback gets nothing more, whatever was asked
///    for; a muted source gets nothing more unless a standing request naming
///    that very source matches -- one for every source (`*`) does not
///    reach a muted one.
/// 2. A standing request matches ([`matching_request`]): the channel it
///    names when that can be used; else the source's chosen channel
///    ([`SourcePref::channel`]) when that can; else the router's own pick.
///    Nothing more when the legacy path already used that channel. A
///    standing request comes before being away, and the hourly limit does
///    not apply: the person asked for it.
/// 3. Away: something that needs them (high or critical) is said in an
///    open voice session, else sent to their phone's chat, else to the
///    desktop; normal news is batched; low is kept for their return.
/// 4. A legacy notice with nothing asked for gets nothing more -- the
///    promise that keeps this safe. A source's chosen channel alone does
///    not count as asking: it says where the router reaches them when the
///    router chooses, and for a legacy notice it does not.
/// 5. A new source's notice: low is kept for the brief; otherwise the
///    source's chosen channel when it can be used, else the router's own
///    pick ([`auto_channel`], which in quiet hours goes to the desk or the
///    chat rather than a voice session); over the hourly limit, anything
///    below high that would interrupt is batched instead.
/// 6. Critical escalates until answered or seen, wherever it went first --
///    except a legacy notice, which escalates only when the person made it
///    critical (a standing request's urgency, or their choice for its
///    source), never on its own urgency alone: that is its source's default
///    (a medication reminder is critical by default), and its own path
///    decides how hard it tries.
pub fn plan(
    notice: &Notice,
    legacy: &[Channel],
    person: &PersonNow,
    settings: &NoticeSettings,
    interruptions: u32,
) -> Plan {
    if source(&notice.source).is_some_and(|i| i.own_action) {
        return Plan { why: "feedback on your own action".into(), ..Plan::default() };
    }
    let pref = settings.pref(&notice.source);
    let muted = pref.is_some_and(|p| p.muted);
    // Muting is the standing choice; a standing request naming this source
    // is a newer, explicit one ("keep me informed about Paseo agents by
    // voice"), so it wins. One for every source does not: "everything by
    // voice" was not said with a muted source in mind.
    let request = if muted {
        matching_named_request(settings, &notice.source, &notice.about)
    } else {
        matching_request(settings, &notice.source, &notice.about)
    };
    if muted && request.is_none() {
        return Plan { why: "you muted this source".into(), ..Plan::default() };
    }
    let away = settings.is_away(person.now);
    let raised = request.and_then(|r| r.urgency).or_else(|| pref.and_then(|p| p.urgency));
    let urgency = raised.unwrap_or(notice.urgency);
    let delivered_before = !legacy.is_empty() || notice.legacy;
    let escalate = if delivered_before {
        raised == Some(Urgency::Critical)
    } else {
        urgency == Urgency::Critical
    };
    let preferred = pref.and_then(|p| p.channel).filter(|c| usable(*c, notice, person, urgency));
    let fresh = |c: Channel| if legacy.contains(&c) { Vec::new() } else { vec![c] };

    if let Some(request) = request {
        let asked = request
            .channel
            .map(|c| phone_stand_in(c, person).unwrap_or(c))
            .filter(|c| usable(*c, notice, person, urgency));
        let c = asked.or(preferred).unwrap_or_else(|| choose(notice, person, away, urgency));
        let mut why = format!("you asked for {}", request.in_words());
        if let Some(wanted) = request.channel
            && asked.is_none()
        {
            let reason = if person.can_use(wanted) && !wanted.carries(notice) {
                "can't carry this one"
            } else {
                "can't reach you now"
            };
            why.push_str(&format!("; {} {reason}", wanted.as_str()));
        }
        return Plan { channels: fresh(c), hold: Hold::No, escalate, why };
    }

    if away {
        return match urgency {
            Urgency::High | Urgency::Critical => {
                let c = if usable(Channel::Voice, notice, person, urgency) {
                    Channel::Voice
                } else {
                    phone_channel(notice, person).unwrap_or(Channel::Desktop)
                };
                Plan {
                    channels: fresh(c),
                    hold: Hold::No,
                    escalate,
                    why: "you're away and this needs you".into(),
                }
            }
            Urgency::Normal => {
                Plan { hold: Hold::Batch, why: "you're away: batched".into(), ..Plan::default() }
            }
            Urgency::Low => Plan {
                hold: Hold::Brief,
                why: "you're away: kept for your return".into(),
                ..Plan::default()
            },
        };
    }

    if !legacy.is_empty() || notice.legacy {
        // What went to the desktop goes to their phone as well while they are
        // away from the desk and not in the app on the phone itself: turning
        // a phone's notifications on is asking for that. Not what is only
        // good to know, nor in quiet hours unless it must reach them, nor
        // when it reached them some other way already -- said in a voice
        // session, sent to their chat, rung. (Feedback on their own action
        // and a muted source never get this far.)
        let told_otherwise = person.voice_open
            || legacy.iter().any(|c| matches!(c, Channel::Chat | Channel::Call | Channel::Voice));
        if legacy.contains(&Channel::Desktop)
            && !legacy.contains(&Channel::Push)
            && person.phone
            && !person.at_desk
            && !person.on_phone
            && urgency >= Urgency::Normal
            && !(person.quiet && urgency < Urgency::Critical)
            && !told_otherwise
        {
            return Plan {
                channels: vec![Channel::Push],
                hold: Hold::No,
                escalate,
                why: "on the desktop as before, and on your phone: you're away from the desk"
                    .into(),
            };
        }
        return Plan { why: "delivered as before".into(), ..Plan::default() };
    }

    if urgency == Urgency::Low {
        return Plan {
            hold: Hold::Brief,
            why: "good to know: kept for the brief".into(),
            ..Plan::default()
        };
    }
    let c = preferred.unwrap_or_else(|| choose(notice, person, away, urgency));
    let limited = settings.limit_per_hour > 0 && interruptions >= settings.limit_per_hour;
    if limited && urgency < Urgency::High && c.interrupts() {
        return Plan {
            hold: Hold::Batch,
            why: "over your hourly limit: batched".into(),
            ..Plan::default()
        };
    }
    let why = if preferred.is_none() && person.quiet && person.voice_open && c != Channel::Voice {
        "quiet hours: not said aloud"
    } else if preferred.is_some() {
        "where you chose for this source"
    } else {
        "the best place to reach you now"
    };
    Plan { channels: vec![c], hold: Hold::No, escalate, why: why.into() }
}

/// The next channel to try for a must-reach notice that has gone
/// [`ESCALATE_AFTER`] unanswered on the ones it already used: the desktop,
/// then a notification on their phone, then the phone's chat, then a call
/// when calls are allowed. A channel
/// that did not take it is tried again, up to [`ESCALATION_TRIES`] times in
/// all, and then passed over: a call nobody picks up is not rung forever.
/// `None` when there is nowhere further to go.
pub fn next_escalation(notice: &Notice, person: &PersonNow) -> Option<Channel> {
    let took = |c: Channel| notice.deliveries.iter().any(|d| d.channel == c && d.ok);
    let failed = |c: Channel| notice.deliveries.iter().filter(|d| d.channel == c && !d.ok).count();
    [Channel::Desktop, Channel::Push, Channel::Chat, Channel::Call]
        .into_iter()
        .find(|c| !took(*c) && failed(*c) < ESCALATION_TRIES && person.can_use(*c))
}

// ── Words ────────────────────────────────────────────────────────────────

/// What is said aloud: who it is from, then the line, then the question's
/// answers with the recommended one named. No markdown, ids or links. The
/// line is ended as a sentence when it is not already, so a voice pauses
/// before the options rather than running on into them.
pub fn spoken_line(n: &Notice) -> String {
    let mut out = String::new();
    let text = plain(&n.text);
    let title = plain(&n.title);
    if !title.is_empty() && !text.to_lowercase().starts_with(&title.to_lowercase()) {
        out.push_str(&title);
        if !text.is_empty() {
            out.push_str(": ");
        }
    }
    out.push_str(&text);
    let ended = |c: char| matches!(c, '.' | '!' | '?' | '\u{2026}' | '"' | '\u{201d}');
    if !out.is_empty() && !out.ends_with(ended) {
        out.push('.');
    }
    if !n.answers.is_empty() {
        let labels: Vec<String> = n.answers.iter().map(|a| plain(&a.label)).collect();
        out.push_str(&format!(" Your options: {}.", labels.join(", ")));
        if let Some(rec) = n.recommended_answer() {
            out.push_str(&format!(" I'd say {}.", plain(&rec.label)));
        }
    }
    out
}

/// What is posted in the person's chat: the title in bold, the line, and
/// the answers as a short list.
///
/// The title, the line and the answers' labels may all be a stranger's
/// words -- a sender's name, a subject, an agent's question -- so each is
/// put on one line and its Markdown escaped ([`escape_markdown`]): what
/// they wrote is shown as written, and cannot become a link, a heading or
/// a quote that looks like Jatayu's own.
pub fn chat_line(n: &Notice) -> String {
    let title = escape_markdown(&one_line(&n.title));
    let text = escape_markdown(&one_line(&n.text));
    let mut out = match (title.is_empty(), text.is_empty()) {
        (false, false) => format!("**{title}**: {text}"),
        (false, true) => format!("**{title}**"),
        (true, _) => text,
    };
    if !n.answers.is_empty() {
        out.push_str("\n\n");
        for (i, a) in n.answers.iter().enumerate() {
            let mark = if n.recommended == Some(i) { " (recommended)" } else { "" };
            out.push_str(&format!("- {}{}\n", escape_markdown(&one_line(&a.label)), mark));
        }
        out.push_str("\nReply with your answer.");
    }
    out
}

/// Backslash-escape everything Markdown could act on, so a stranger's words
/// put into a message that is otherwise markup are shown as written: `*`,
/// `_`, `` ` ``, `~` (emphasis, code, strike), `[`, `]`, `(`, `)`, `!`
/// (links and pictures), `#`, `+`, `-`, `>`, `|` (headings, lists, quotes,
/// tables), `<` (raw HTML, which a chat would otherwise pass on as live
/// markup) and the backslash itself. Every one is ASCII punctuation, which
/// CommonMark lets a backslash escape anywhere.
pub fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '*'
                | '_'
                | '`'
                | '['
                | ']'
                | '('
                | ')'
                | '#'
                | '+'
                | '-'
                | '!'
                | '<'
                | '>'
                | '|'
                | '~'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `s` on one line: every run of whitespace, line breaks included, one
/// space. A notice's line is one line by design; a stranger's line break
/// must not start a list or a heading in the chat.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "While you were out": what came in since `since`, grouped by source,
/// with what still needs them first. `None` when nothing did. Plain text,
/// for a channel to dress: [`chat_line`] escapes it, [`spoken_line`] reads
/// it.
pub fn away_digest(log: &NoticeLog, since: Timestamp) -> Option<String> {
    let recent: Vec<&Notice> = log
        .notices
        .iter()
        .filter(|n| n.created_at >= since)
        .filter(|n| !source(&n.source).is_some_and(|s| s.own_action))
        .collect();
    if recent.is_empty() {
        return None;
    }
    let needs: Vec<&&Notice> = recent.iter().filter(|n| n.needs_answer()).collect();
    let mut out = String::new();
    if !needs.is_empty() {
        out.push_str(&format!(
            "{} need{} you: ",
            needs.len(),
            if needs.len() == 1 { "s" } else { "" }
        ));
        let lines: Vec<String> = needs
            .iter()
            .take(5)
            .map(|n| format!("{} ({})", one_line(&n.text), one_line(&n.title)))
            .collect();
        out.push_str(&lines.join("; "));
        out.push_str(". ");
    }
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for n in recent.iter().filter(|n| !n.needs_answer()) {
        let name = source(&n.source).map_or("Other", |s| s.name);
        match counts.iter_mut().find(|(k, _)| *k == name) {
            Some((_, c)) => *c += 1,
            None => counts.push((name, 1)),
        }
    }
    if !counts.is_empty() {
        let parts: Vec<String> = counts.iter().map(|(k, c)| format!("{k}: {c}")).collect();
        out.push_str(&format!("Also: {}.", parts.join(", ")));
    }
    Some(out.trim().to_string())
}

/// Lower-case words with punctuation taken out and spaces squeezed: the form
/// [`own_words`], [`matching_request`] and [`Notice::answer_named`] compare.
///
/// Written for what people say and type, in any script:
/// - an apostrophe joins rather than splits, whichever one the keyboard or
///   the recogniser used (`'`, U+2019, U+2018, U+02BC, `` ` ``, U+00B4,
///   U+2032, U+FF07), so "don't" and "dont" are one word;
/// - curly quotes, dashes, ellipses and other punctuation and symbols (CJK,
///   Arabic, Devanagari and fullwidth punctuation, arrows, emoji) are
///   spaces;
/// - letters keep their accents ("cafe" and "café" differ), but an accent
///   typed as a separate mark is joined to its letter first (NFC), so a
///   name a Mac decomposed matches the same name typed elsewhere; marks
///   that are part of a script (a Devanagari vowel sign) stay part of the
///   word;
/// - invisible joiners (soft hyphen, zero-width joiners, variation
///   selectors) are dropped.
pub fn normalize_words(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let joined: String = s.chars().filter(|c| !is_dropped(*c)).collect();
    let lower = joined.to_lowercase();
    let mapped: String = lower.nfc().map(|c| if is_word_break(c) { ' ' } else { c }).collect();
    one_line(&mapped)
}

/// What [`normalize_words`] drops outright: apostrophes, so a contraction
/// stays one word, and characters that are invisible inside a word.
fn is_dropped(c: char) -> bool {
    matches!(
        c,
        '\'' | '\u{2018}'
            | '\u{2019}'
            | '\u{02bc}'
            | '`'
            | '\u{b4}'
            | '\u{2032}'
            | '\u{ff07}'
            | '\u{ad}'
            | '\u{200c}'
            | '\u{200d}'
            | '\u{2060}'
            | '\u{feff}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

/// What [`normalize_words`] reads as a space: whitespace and control
/// characters, ASCII punctuation and symbols, and the punctuation and
/// symbol blocks of the rest of Unicode -- but never a letter or a digit
/// that happens to live in one (U+00AA, U+00B2).
fn is_word_break(c: char) -> bool {
    if c.is_whitespace() || c.is_control() {
        return true;
    }
    if c.is_ascii() {
        return !c.is_ascii_alphanumeric();
    }
    if c.is_alphanumeric() {
        return false;
    }
    matches!(
        c as u32,
        0x00A1..=0x00BF
            | 0x00D7
            | 0x00F7
            | 0x037E
            | 0x0387
            | 0x055A..=0x055F
            | 0x0589..=0x058A
            | 0x05BE
            | 0x05C0
            | 0x05C3
            | 0x05C6
            | 0x05F3..=0x05F4
            | 0x0609..=0x060D
            | 0x061B
            | 0x061D..=0x061F
            | 0x066A..=0x066D
            | 0x06D4
            | 0x0964..=0x0965
            | 0x0970
            | 0x0DF4
            | 0x0E4F
            | 0x0E5A..=0x0E5B
            | 0x10FB
            | 0x1360..=0x1368
            | 0x2000..=0x206F
            | 0x20A0..=0x20CF
            | 0x2100..=0x214F
            | 0x2190..=0x2BFF
            | 0x2E00..=0x2E7F
            | 0x3000..=0x3003
            | 0x3008..=0x3011
            | 0x3014..=0x301F
            | 0x3030
            | 0x303D
            | 0x30FB
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6B
            | 0xFF01..=0xFF0F
            | 0xFF1A..=0xFF20
            | 0xFF3B..=0xFF40
            | 0xFF5B..=0xFF65
            | 0x1F000..=0x1FAFF
    )
}

/// Whether the normalized `needle` is found in the normalized `hay` as
/// whole words, in order: "merge it" is in "tell it to merge it", "merge"
/// is not in "emerge". An empty needle is found nowhere.
fn contains_words(hay: &str, needle: &str) -> bool {
    !needle.is_empty() && !hay.is_empty() && format!(" {hay} ").contains(&format!(" {needle} "))
}

/// Whether `words` are the person's own: every one of them, in order, is
/// in what they `said` -- ignoring case and punctuation, as
/// [`normalize_words`] reads them. The test that lets their words be passed
/// on to a helper without being read back, because nobody else wrote them.
pub fn own_words(words: &str, said: &str) -> bool {
    contains_words(&normalize_words(said), &normalize_words(words))
}

/// Whether a recogniser was sure enough of what it heard. `None` -- a
/// recogniser that gives no confidence -- counts as sure here; the sense
/// check still runs.
pub fn sure_enough(confidence: Option<f32>) -> bool {
    confidence.is_none_or(|c| c.is_nan() || c >= MIN_HEARD_CONFIDENCE)
}

/// Text for speech and a lock screen: markdown emphasis, links and
/// backticks taken out, whitespace squeezed.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' | '_' | '`' | '#' => {}
            '[' => {
                // [label](url) -> label
                let mut label = String::new();
                let mut closed = false;
                for d in chars.by_ref() {
                    if d == ']' {
                        closed = true;
                        break;
                    }
                    label.push(d);
                }
                out.push_str(&label);
                if closed && chars.peek() == Some(&'(') {
                    for d in chars.by_ref() {
                        if d == ')' {
                            break;
                        }
                    }
                }
            }
            _ => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `s` cut to `max` characters, on a character boundary, with an ellipsis.
pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentSettings, QuietHours};
    use Channel::{Call, Chat, Desktop, Email, Panel, Push, Thread, Voice};
    use Urgency::{Critical, High, Low, Normal};

    #[test]
    fn a_notification_names_the_app_it_is_about_and_none_for_the_rest() {
        assert_eq!(app_for_key(Some("mail-new:abc"), Some("mail")), Some("mail"));
        assert_eq!(app_for_key(Some("reminder:1"), None), Some("todo"));
        assert_eq!(app_for_key(Some("event-soon:x"), None), Some("calendar"));
        assert_eq!(app_for_key(Some("meeting:x"), None), Some("notes"));
        assert_eq!(app_for_key(Some("dose:x"), Some("health")), Some("health"));
        assert_eq!(app_for_key(Some("thread:9"), Some("mail")), Some("mail"), "by its domain");
        assert_eq!(app_for_key(None, Some("news")), Some("feed"));
        for none in
            ["job:1", "routine:2", "backup", "timer:3", "account:4", "notice:5", "mail-send:6"]
        {
            assert_eq!(app_for_key(Some(none), Some("mail")), None, "{none}");
        }
        assert_eq!(app_for_key(None, None), None);
    }

    fn now() -> Timestamp {
        "2026-12-03T15:00:00Z".parse().unwrap()
    }

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn mins(n: i64) -> SignedDuration {
        SignedDuration::from_mins(n)
    }

    fn notice(source: &str, urgency: Urgency) -> Notice {
        Notice::new(source, "Title", "Something happened.", urgency, now())
    }

    fn asking(source: &str, urgency: Urgency) -> Notice {
        notice(source, urgency).with_answers(
            vec![NoticeAnswer::new("Allow", "allow"), NoticeAnswer::new("Deny", "deny")],
            Some(0),
        )
    }

    fn nowhere() -> PersonNow {
        PersonNow::nowhere(now())
    }

    fn with(change: impl FnOnce(&mut PersonNow)) -> PersonNow {
        let mut person = nowhere();
        change(&mut person);
        person
    }

    fn chat_ready() -> PersonNow {
        with(|p| p.chat_ready = true)
    }

    fn request(
        source: &str,
        about: &str,
        channel: Option<Channel>,
        made: Timestamp,
    ) -> StandingRequest {
        StandingRequest::new(source, about, channel, None, Until::Stop, "", made)
    }

    fn settings_with(requests: Vec<StandingRequest>) -> NoticeSettings {
        let mut settings = NoticeSettings::default();
        for r in requests {
            settings.add(r);
        }
        settings
    }

    fn away_settings() -> NoticeSettings {
        NoticeSettings {
            away: Some(Away {
                said: "out for a hike".into(),
                since: now() - mins(30),
                until: None,
            }),
            ..NoticeSettings::default()
        }
    }

    fn pref(source: &str, urgency: Option<Urgency>, channel: Option<Channel>) -> SourcePref {
        SourcePref { source: source.into(), urgency, channel, muted: false }
    }

    // ── Kept from the contract ──

    #[test]
    fn the_persons_own_words_are_found_in_what_they_said() {
        assert!(own_words("migrate, keep a backup", "Tell chipmunk: migrate, keep a backup."));
        assert!(own_words("Merge it", "tell the pony to merge it"));
        assert!(!own_words("merge it now", "tell the pony to merge it"));
        assert!(!own_words("", "anything"));
        assert!(!own_words("delete everything", "tell it to delete"));
    }

    #[test]
    fn a_legacy_notice_with_nothing_asked_for_gets_nothing_more() {
        let n = Notice::new("mail", "Sam", "Lunch?", Urgency::Normal, now());
        let p = plan(
            &n,
            &[Channel::Desktop],
            &PersonNow::nowhere(now()),
            &NoticeSettings::default(),
            0,
        );
        assert!(p.channels.is_empty());
        assert_eq!(p.hold, Hold::No);
    }

    #[test]
    fn a_standing_request_for_voice_adds_voice_while_a_session_is_open() {
        let mut settings = NoticeSettings::default();
        settings.add(StandingRequest::new(
            "helpers",
            "",
            Some(Channel::Voice),
            None,
            Until::VoiceEnds,
            "keep me posted by voice",
            now(),
        ));
        let mut person = PersonNow::nowhere(now());
        person.voice_open = true;
        let n = Notice::new(
            "helpers",
            "Paseo · brave chipmunk",
            "Finished saved filters.",
            Urgency::Normal,
            now(),
        );
        let p = plan(&n, &[], &person, &settings, 0);
        assert_eq!(p.channels, vec![Channel::Voice]);
    }

    // ── Sources ──

    #[test]
    fn every_key_set_today_is_read_as_its_source() {
        let cases: &[(Option<&str>, Option<&str>, &str)] = &[
            (Some("mail:0193a1b2-7c00-7000-8000-000000000001"), Some("mail"), "mail"),
            (Some("mail-new:0193-account:0193-message"), Some("mail"), "mail"),
            (Some("mail-send:0193-draft"), Some("mail"), "mail"),
            (Some("mail-deadline:0193-task"), Some("tasks"), "reminders"),
            (Some("event-new:0193-calendar:uid-1@example.com"), Some("calendars"), "calendar"),
            (Some("calendar-new:0193-calendar"), Some("calendars"), "calendar"),
            (Some("event-soon:0193-calendar:uid-1@example.com"), Some("calendars"), "calendar"),
            (Some("event-soon:several"), Some("calendars"), "calendar"),
            (Some("reminder:0193-task"), Some("tasks"), "reminders"),
            (Some("deadline:0193-task"), Some("tasks"), "reminders"),
            (Some("dose:0193-medication:1764774000"), Some("health"), "health"),
            (Some("health-stale:0193-source:2026-11-15"), Some("health"), "sync"),
            (Some("health-stale:0193-source:1764774000"), Some("health"), "sync"),
            (Some("account:0193-account:sign-in"), Some("accounts"), "sync"),
            (Some("account:0193-account:mail"), Some("mail"), "sync"),
            (Some("feed:0193-calendar"), Some("calendars"), "sync"),
            (Some("calendars:0193-account"), Some("calendars"), "sync"),
            (Some("chat-untrusted:0193-link:ABCDEFGHIJ"), None, "sync"),
            (Some("remote:unreachable"), None, "sync"),
            (Some("remote:restarted"), None, "sync"),
            (Some("job:0193-job"), Some("agent"), "jobs"),
            (Some("update:0193-job"), Some("agent"), "jobs"),
            (Some("update:Watch: CI on PR 412"), Some("agent"), "jobs"),
            (Some("routine:0193-routine"), Some("agent"), "routines"),
            (Some("routine:0193-routine:subject-1"), Some("agent"), "routines"),
            (Some("meeting:0193-recording"), Some("meetings"), "meetings"),
            (Some("meeting-expiry:0193-recording"), Some("meetings"), "meetings"),
            (Some("money:0193-link"), Some("money"), "money"),
            (Some("news:0193-source"), Some("news"), "feed"),
            (Some("backup"), None, "backup"),
            (Some("helpers:paseo:agent-1:request-1"), Some("agent"), "helpers"),
            (Some("helpers:paseo:down"), Some("agent"), "helpers"),
            (Some("timer:0193-timer"), None, "reminders"),
            (None, Some("files"), "app"),
            (None, Some("meetings"), "meetings"),
            (None, None, "other"),
        ];
        for (key, domain, want) in cases {
            assert_eq!(source_for_key(*key, *domain), *want, "{key:?} in {domain:?}");
            assert!(source(want).is_some(), "{want} is a source");
        }
    }

    #[test]
    fn a_key_nobody_knows_falls_back_to_its_domain() {
        assert_eq!(source_for_key(Some("brand-new:1"), Some("tasks")), "reminders");
        assert_eq!(source_for_key(Some("brand-new:1"), Some("accounts")), "sync");
        assert_eq!(source_for_key(Some("brand-new:1"), Some("screentime")), "other");
        assert_eq!(source_for_key(Some(""), Some("mail")), "mail");
        assert_eq!(source_for_key(Some("notice:0193"), None), "other");
    }

    #[test]
    fn every_source_is_listed_once_and_only_one_is_the_persons_own_action() {
        let mut keys: Vec<&str> = SOURCES.iter().map(|s| s.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), SOURCES.len());
        let own: Vec<&str> = SOURCES.iter().filter(|s| s.own_action).map(|s| s.key).collect();
        assert_eq!(own, vec!["app"]);
        assert!(source("other").is_some());
        assert!(source("nobody").is_none());
    }

    #[test]
    fn a_source_matters_as_the_person_chose_else_by_its_default() {
        let mut s = NoticeSettings::default();
        assert_eq!(urgency_for("health", &s), Critical);
        assert_eq!(urgency_for("money", &s), Low);
        assert_eq!(urgency_for("nobody", &s), Normal);
        s.prefs.push(pref("money", Some(High), None));
        assert_eq!(urgency_for("money", &s), High);
        s.prefs.push(pref("health", None, Some(Chat)));
        assert_eq!(
            urgency_for("health", &s),
            Critical,
            "a pref without an urgency keeps the default"
        );
    }

    // ── Names ──

    #[test]
    fn urgency_and_channel_names_read_back() {
        for u in [Low, Normal, High, Critical] {
            assert_eq!(Urgency::parse(u.as_str()), Some(u));
        }
        assert_eq!(Urgency::parse(" Must reach "), Some(Critical));
        assert_eq!(Urgency::parse("whenever"), None);
        for c in Channel::ALL {
            assert_eq!(Channel::parse(c.as_str()), Some(c));
        }
    }

    #[test]
    fn a_channel_is_read_from_how_people_say_it() {
        assert_eq!(Channel::parse("by voice"), Some(Voice));
        assert_eq!(Channel::parse("on my phone"), Some(Push));
        assert_eq!(Channel::parse("push notifications"), Some(Push));
        assert_eq!(Channel::parse("Text me"), Some(Chat));
        assert_eq!(Channel::parse("call me"), Some(Call));
        assert_eq!(Channel::parse("on the desktop"), Some(Desktop));
        assert_eq!(Channel::parse("out loud"), Some(Voice));
        assert_eq!(Channel::parse("in voice mode"), Some(Voice));
        assert_eq!(Channel::parse("in my brief"), Some(Channel::Brief));
        assert_eq!(Channel::parse("e-mail me"), Some(Email));
        assert_eq!(Channel::parse("by pigeon"), None);
        assert_eq!(Channel::parse("on"), None);
        assert_eq!(Channel::parse(""), None);
    }

    #[test]
    fn only_channels_that_reach_the_person_count_as_interruptions() {
        let interrupting: Vec<Channel> =
            Channel::ALL.into_iter().filter(|c| c.interrupts()).collect();
        assert_eq!(interrupting, vec![Panel, Chat, Voice, Call, Push]);
    }

    // ── A notice ──

    #[test]
    fn a_notice_is_trimmed_and_clipped_and_its_recommendation_checked() {
        let long = "x".repeat(MAX_TEXT_CHARS + 50);
        let n = Notice::new("helpers", "  Paseo  ", long, Normal, now());
        assert_eq!(n.title, "Paseo");
        assert_eq!(n.text.chars().count(), MAX_TEXT_CHARS);
        assert!(n.text.ends_with('\u{2026}'));
        assert!(n.is_open());
        let n = n.with_answers(vec![NoticeAnswer::new("Yes", "yes")], Some(3));
        assert_eq!(n.recommended, None);
        assert!(n.recommended_answer().is_none());
        let n = n.with_answers(vec![NoticeAnswer::new("Yes", "yes")], Some(0));
        assert_eq!(n.recommended_answer().map(|a| a.value.as_str()), Some("yes"));
    }

    #[test]
    fn an_answer_is_found_by_its_label_or_value_however_it_is_written() {
        let n = notice("helpers", High).with_answers(
            vec![NoticeAnswer::new("Don't merge", "deny"), NoticeAnswer::new("Merge it", "allow")],
            Some(1),
        );
        let value = |said: &str| n.answer_named(said).map(|a| a.value.clone());
        assert_eq!(value("dont merge").as_deref(), Some("deny"));
        assert_eq!(value("Don\u{2019}t merge.").as_deref(), Some("deny"));
        assert_eq!(value("ALLOW").as_deref(), Some("allow"));
        assert_eq!(value("merge it!").as_deref(), Some("allow"));
        assert_eq!(value("merge"), None, "a whole answer, not a part of one");
        assert_eq!(value("  "), None);
        assert_eq!(value("?!"), None);
    }

    #[test]
    fn what_needs_an_answer() {
        assert!(asking("helpers", Low).needs_answer());
        assert!(notice("helpers", High).needs_answer());
        assert!(notice("helpers", Critical).needs_answer());
        assert!(!notice("helpers", Normal).needs_answer());
        let mut answered = asking("helpers", High);
        answered.state = NoticeState::Answered;
        assert!(!answered.needs_answer());
        // A plain notification today's path showed is never "needs you"...
        let mut reminder = notice("calendar", High);
        reminder.legacy = true;
        assert!(!reminder.needs_answer());
        // ...but a question a turn waits on is, and so is one with answers.
        let mut question =
            notice("questions", High).with_reply(Reply::Question { id: "call-1".into() });
        question.legacy = true;
        assert!(question.needs_answer());
        let mut legacy_ask = asking("questions", Normal);
        legacy_ask.legacy = true;
        assert!(legacy_ask.needs_answer());
    }

    #[test]
    fn a_thread_line_or_a_held_brief_is_not_reaching_the_person() {
        let mut n = notice("jobs", Normal);
        n.delivered(Thread, true, "", now());
        n.delivered(Channel::Brief, true, "held", now());
        n.delivered(Chat, false, "no chat", now());
        assert!(!n.reached());
        n.delivered(Desktop, true, "", now() + mins(1));
        assert!(n.reached());
        assert_eq!(n.updated_at, now() + mins(1));
        assert_eq!(n.deliveries.len(), 4);
    }

    #[test]
    fn a_notice_is_stored_as_tagged_data_and_leaves_out_what_is_empty() {
        let reply = Reply::Helper {
            connection: "paseo".into(),
            helper: "a1".into(),
            ask: HelperAsk::Permission,
            request: Some("r1".into()),
        };
        let json = serde_json::to_value(&reply).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"type": "helper", "connection": "paseo", "helper": "a1", "ask": "permission", "request": "r1"})
        );
        assert_eq!(serde_json::from_value::<Reply>(json).unwrap(), reply);
        let n = notice("jobs", Normal);
        let json = serde_json::to_value(&n).unwrap();
        for absent in ["reply", "legacy", "answers", "held", "seen", "about"] {
            assert!(json.get(absent).is_none(), "{absent}");
        }
        assert_eq!(serde_json::from_value::<Notice>(json).unwrap(), n);
    }

    // ── The log ──

    #[test]
    fn a_newer_notice_replaces_an_open_one_with_its_key_and_keeps_its_history() {
        let mut log = NoticeLog::default();
        let mut older = notice("sync", Low).with_key("account:1:mail");
        older.held = true;
        older.delivered(Desktop, true, "", now());
        let older_id = older.id;
        log.push(older);
        let unrelated = notice("sync", Low).with_key("account:2:mail");
        let unrelated_id = unrelated.id;
        log.push(unrelated);
        let newer = Notice::new("sync", "Mail", "Syncing again", Low, now() + mins(5))
            .with_key("account:1:mail");
        let newer_id = newer.id;
        log.push(newer);
        assert_eq!(log.notices.len(), 3);
        let older = log.get(older_id).unwrap();
        assert_eq!(older.state, NoticeState::Resolved);
        assert!(!older.held, "no longer waiting for a batch");
        assert_eq!(older.updated_at, now() + mins(5));
        assert_eq!(older.deliveries.len(), 1, "its history is kept");
        assert!(log.get(unrelated_id).unwrap().is_open());
        assert_eq!(log.open_with_key("account:1:mail").map(|n| n.id), Some(newer_id));
        assert_eq!(log.open_with_key_mut("account:1:mail").map(|n| n.id), Some(newer_id));
    }

    #[test]
    fn a_settled_notice_is_left_alone_by_a_newer_one_with_its_key() {
        let mut log = NoticeLog::default();
        let mut answered = asking("helpers", High).with_key("helpers:p:a:r");
        answered.state = NoticeState::Answered;
        let id = answered.id;
        let updated = answered.updated_at;
        log.push(answered);
        log.push(
            Notice::new("helpers", "P", "Again", High, now() + mins(1)).with_key("helpers:p:a:r"),
        );
        assert_eq!(log.get(id).unwrap().state, NoticeState::Answered);
        assert_eq!(log.get(id).unwrap().updated_at, updated);
    }

    #[test]
    fn the_same_notice_pushed_twice_is_kept_once_as_it_is_now() {
        let mut log = NoticeLog::default();
        let mut n = notice("jobs", Normal).with_key("update:1");
        log.push(n.clone());
        log.push(notice("jobs", Normal));
        n.seen = true;
        log.push(n.clone());
        assert_eq!(log.notices.len(), 2);
        assert!(log.get(n.id).unwrap().seen);
        assert!(log.get(n.id).unwrap().is_open(), "never resolved by itself");
        assert_eq!(log.notices[0].id, n.id, "it keeps its place");
    }

    #[test]
    fn the_log_keeps_the_newest_and_never_drops_a_waiting_question_for_news() {
        let mut log = NoticeLog::default();
        let question = asking("helpers", High);
        let question_id = question.id;
        log.push(question);
        let mut first_news = None;
        for i in 0..MAX_NOTICES_KEPT + 10 {
            let made = now() + SignedDuration::from_secs(i as i64);
            let mut n = Notice::new("mail", "Sam", format!("Mail {i}"), Normal, made);
            n.legacy = true;
            first_news.get_or_insert(n.id);
            log.push(n);
        }
        assert_eq!(log.notices.len(), MAX_NOTICES_KEPT);
        assert!(log.get(question_id).is_some(), "the waiting question stays");
        assert!(log.get(first_news.unwrap()).is_none(), "the oldest news goes");
        assert_eq!(log.notices.last().unwrap().text, format!("Mail {}", MAX_NOTICES_KEPT + 9));
    }

    #[test]
    fn a_log_of_nothing_but_questions_drops_its_oldest() {
        let mut log = NoticeLog::default();
        let first = asking("helpers", High);
        let first_id = first.id;
        log.push(first);
        for _ in 0..MAX_NOTICES_KEPT {
            log.push(asking("helpers", High));
        }
        assert_eq!(log.notices.len(), MAX_NOTICES_KEPT);
        assert!(log.get(first_id).is_none());
    }

    #[test]
    fn what_needs_an_answer_is_listed_most_urgent_then_newest() {
        let mut log = NoticeLog::default();
        let old_high = Notice::new("helpers", "a", "old high", High, now());
        let new_high = Notice::new("helpers", "b", "new high", High, now() + mins(1));
        let critical = Notice::new("health", "c", "critical", Critical, now() - mins(5));
        let news = Notice::new("jobs", "d", "news", Normal, now());
        let want = vec![critical.id, new_high.id, old_high.id];
        for n in [old_high, new_high, critical, news] {
            log.push(n);
        }
        let ids: Vec<NoticeId> = log.needing_answer().iter().map(|n| n.id).collect();
        assert_eq!(ids, want);
    }

    #[test]
    fn notices_past_their_deadline_or_expiry_expire_once() {
        let mut log = NoticeLog::default();
        let mut past_deadline = asking("helpers", High).with_deadline(Some(now() - mins(1)));
        past_deadline.held = true;
        let mut past_expiry = notice("jobs", Normal);
        past_expiry.expires_at = Some(now());
        let future = notice("jobs", Normal).with_deadline(Some(now() + mins(1)));
        let mut answered = asking("helpers", High).with_deadline(Some(now() - mins(1)));
        answered.state = NoticeState::Answered;
        let ids = [past_deadline.id, past_expiry.id, future.id, answered.id];
        for n in [past_deadline, past_expiry, future, answered] {
            log.push(n);
        }
        assert_eq!(log.expire(now()), 2);
        let states: Vec<NoticeState> = ids.iter().map(|id| log.get(*id).unwrap().state).collect();
        assert_eq!(
            states,
            vec![
                NoticeState::Expired,
                NoticeState::Expired,
                NoticeState::Open,
                NoticeState::Answered
            ]
        );
        assert!(!log.get(ids[0]).unwrap().held, "an expired notice is not sent in a batch");
        assert_eq!(log.get(ids[0]).unwrap().updated_at, now());
        assert_eq!(log.expire(now()), 0);
    }

    // ── The person's half ──

    #[test]
    fn standing_requests_are_kept_newest_first_and_ended_ones_go_first() {
        let mut s = NoticeSettings::default();
        let mut ended = request("mail", "", None, now() - mins(100));
        ended.end("you asked me to stop", now() - mins(50));
        let ended_id = ended.id.clone();
        s.add(ended);
        let mut oldest_active = None;
        for i in 0..MAX_STANDING {
            let r = request("helpers", "", None, now() + SignedDuration::from_secs(i as i64));
            oldest_active.get_or_insert(r.id.clone());
            s.add(r);
        }
        assert_eq!(s.standing.len(), MAX_STANDING);
        assert!(s.standing.iter().all(|r| r.id != ended_id), "the ended one went first");
        let active = s.active();
        assert_eq!(active.len(), MAX_STANDING);
        assert!(active.windows(2).all(|w| w[0].created_at >= w[1].created_at));
        s.add(request("helpers", "", None, now() + mins(999)));
        assert_eq!(s.standing.len(), MAX_STANDING);
        assert!(
            s.standing.iter().all(|r| Some(&r.id) != oldest_active.as_ref()),
            "then the oldest"
        );
    }

    #[test]
    fn ending_a_request_twice_keeps_the_first_reason() {
        let mut r = request("helpers", "", Some(Voice), now());
        assert!(r.is_active());
        r.end("voice mode ended", now() + mins(1));
        r.end("you asked me to stop", now() + mins(2));
        assert!(!r.is_active());
        assert_eq!(r.ended_why, "voice mode ended");
        assert_eq!(r.ended_at, Some(now() + mins(1)));
    }

    #[test]
    fn away_holds_until_its_time_or_until_ended() {
        let mut s = NoticeSettings::default();
        assert!(!s.is_away(now()));
        s.away = Some(Away { said: "out for a hike".into(), since: now(), until: None });
        assert!(s.is_away(now() + mins(600)));
        s.away =
            Some(Away { said: "back at 4".into(), since: now(), until: Some(now() + mins(60)) });
        assert!(s.is_away(now() + mins(59)));
        assert!(!s.is_away(now() + mins(60)));
    }

    #[test]
    fn a_request_is_said_back_in_words() {
        let r = StandingRequest::new("helpers", "", Some(Voice), None, Until::VoiceEnds, "", now());
        assert_eq!(r.in_words(), "Agents and helpers, by voice, until you end voice mode");
        let r = StandingRequest::new(
            "helpers",
            "brave chipmunk",
            Some(Chat),
            None,
            Until::EndOfDay,
            "",
            now(),
        );
        assert_eq!(
            r.in_words(),
            "Agents and helpers (brave chipmunk), in your chat, until the end of your day"
        );
        let r = StandingRequest::new("*", "", None, None, Until::Stop, "", now());
        assert_eq!(r.in_words(), "everything, wherever you are, until you tell me to stop");
        assert_eq!(Until::BackAtDesk.in_words(), "until you're back at your desk");
    }

    #[test]
    fn a_requests_time_is_said_on_the_persons_clock_never_as_a_timestamp() {
        let zone = jiff::tz::TimeZone::get("Asia/Kolkata").unwrap();
        // now() is 20:30 in Kolkata on Thursday 3 December.
        let said = |local: &str| Until::At { at: kolkata(local) }.in_words_for(&zone, now());
        assert_eq!(said("2026-12-03T22:00"), "until 22:00");
        assert_eq!(said("2026-12-04T09:00"), "until tomorrow 09:00");
        assert_eq!(said("2026-12-05T09:00"), "until Sat 5 Dec, 09:00");
        assert_eq!(said("2027-01-04T09:00"), "until Mon 4 Jan 2027, 09:00");
        let r = StandingRequest::new(
            "helpers",
            "",
            Some(Voice),
            None,
            Until::At { at: kolkata("2026-12-03T22:00") },
            "",
            now(),
        );
        assert_eq!(r.in_words_for(&zone, now()), "Agents and helpers, by voice, until 22:00");
        // What has no time reads the same either way.
        assert_eq!(Until::VoiceEnds.in_words_for(&zone, now()), Until::VoiceEnds.in_words());
        // With no zone at hand, UTC in words -- not the stored timestamp.
        let r = StandingRequest::new(
            "helpers",
            "",
            Some(Voice),
            None,
            Until::At { at: at("2026-12-03T23:00:00Z") },
            "",
            now(),
        );
        assert_eq!(r.in_words(), "Agents and helpers, by voice, until Thu 3 Dec, 23:00 UTC");
        assert!(!r.in_words().contains("2026-12-03T"), "{}", r.in_words());
    }

    #[test]
    fn a_request_saved_before_its_end_was_kept_still_reads() {
        let r = StandingRequest::new("helpers", "", None, None, Until::EndOfDay, "", now());
        assert_eq!(r.ends_at, None);
        let json = serde_json::to_value(&r).unwrap();
        assert!(json.get("endsAt").is_none(), "not written while unset");
        assert_eq!(serde_json::from_value::<StandingRequest>(json).unwrap(), r);
        let mut r = r;
        r.ends_at = Some(now() + mins(420));
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["endsAt"], serde_json::json!("2026-12-03T22:00:00Z"));
        assert_eq!(serde_json::from_value::<StandingRequest>(json).unwrap(), r);
    }

    #[test]
    fn settings_saved_without_a_limit_get_the_default() {
        let s: NoticeSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, NoticeSettings::default());
        assert_eq!(s.limit_per_hour, DEFAULT_LIMIT_PER_HOUR);
    }

    // ── The person's day ──

    fn in_kolkata(quiet: Option<(&str, &str)>) -> AgentSettings {
        let mut s =
            AgentSettings { timezone: Some("Asia/Kolkata".into()), ..AgentSettings::default() };
        if let Some((start, end)) = quiet {
            s.quiet_hours = QuietHours { enabled: true, start: start.into(), end: end.into() };
        }
        s
    }

    /// `local`, a wall-clock time in Kolkata (no daylight saving), as a
    /// timestamp.
    fn kolkata(local: &str) -> Timestamp {
        let zone = jiff::tz::TimeZone::get("Asia/Kolkata").unwrap();
        local.parse::<jiff::civil::DateTime>().unwrap().to_zoned(zone).unwrap().timestamp()
    }

    #[test]
    fn the_day_ends_when_quiet_hours_start() {
        let s = in_kolkata(Some(("23:00", "06:30")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-03T15:00")), Some(kolkata("2026-12-03T23:00")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-03T22:59")), Some(kolkata("2026-12-03T23:00")));
    }

    #[test]
    fn a_request_made_inside_the_night_ends_at_the_next_one() {
        let s = in_kolkata(Some(("23:00", "06:30")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-03T23:00")), Some(kolkata("2026-12-04T23:00")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-03T23:30")), Some(kolkata("2026-12-04T23:00")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-04T03:00")), Some(kolkata("2026-12-04T23:00")));
        // Once the night is over, the day that began ends tonight.
        assert_eq!(end_of_day(&s, kolkata("2026-12-04T06:30")), Some(kolkata("2026-12-04T23:00")));
    }

    #[test]
    fn with_quiet_hours_off_the_day_ends_at_ten() {
        let s = in_kolkata(None);
        assert_eq!(end_of_day(&s, kolkata("2026-12-03T10:00")), Some(kolkata("2026-12-03T22:00")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-03T21:59")), Some(kolkata("2026-12-03T22:00")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-03T22:00")), Some(kolkata("2026-12-04T22:00")));
        // Quiet hours that start as they end are no night at all.
        let none = in_kolkata(Some(("08:00", "08:00")));
        assert_eq!(
            end_of_day(&none, kolkata("2026-12-03T10:00")),
            Some(kolkata("2026-12-03T22:00"))
        );
        // Nor are ones that cannot be read.
        let unreadable = in_kolkata(Some(("late", "early")));
        assert_eq!(
            end_of_day(&unreadable, kolkata("2026-12-03T10:00")),
            Some(kolkata("2026-12-03T22:00"))
        );
    }

    #[test]
    fn a_night_that_starts_after_midnight_ends_the_day_after_midnight() {
        let s = in_kolkata(Some(("01:00", "06:00")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-03T12:00")), Some(kolkata("2026-12-04T01:00")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-04T00:30")), Some(kolkata("2026-12-04T01:00")));
        assert_eq!(end_of_day(&s, kolkata("2026-12-04T02:00")), Some(kolkata("2026-12-05T01:00")));
    }

    #[test]
    fn the_day_is_reckoned_in_the_persons_zone() {
        let s = AgentSettings {
            timezone: Some("America/Los_Angeles".into()),
            ..AgentSettings::default()
        };
        // 15:00 UTC is 07:00 in Los Angeles; its 22:00 is 06:00 UTC the next day.
        assert_eq!(end_of_day(&s, now()), Some(at("2026-12-04T06:00:00Z")));
        assert_eq!(tonight(&s, now()), Some(at("2026-12-04T06:00:00Z")));
    }

    #[test]
    fn tonight_is_the_night_they_are_in_or_else_the_next() {
        let s = in_kolkata(Some(("23:00", "06:30")));
        assert_eq!(tonight(&s, kolkata("2026-12-03T15:00")), Some(kolkata("2026-12-03T23:00")));
        assert_eq!(tonight(&s, kolkata("2026-12-03T23:30")), Some(kolkata("2026-12-03T23:00")));
        assert_eq!(tonight(&s, kolkata("2026-12-04T03:00")), Some(kolkata("2026-12-03T23:00")));
        assert_eq!(tonight(&s, kolkata("2026-12-04T07:00")), Some(kolkata("2026-12-04T23:00")));
    }

    #[test]
    fn an_end_of_day_request_ends_at_its_own_moment() {
        let mut r =
            StandingRequest::new("helpers", "", Some(Voice), None, Until::EndOfDay, "", now());
        r.ends_at = Some(now() + mins(420));
        // What the person's day looks like now does not move it.
        let mut person = with(|p| p.end_of_day = Some(now() + mins(60)));
        person.now = now() + mins(61);
        assert_eq!(request_ends(&r, &person, true, false), None);
        person.now = now() + mins(420);
        assert_eq!(request_ends(&r, &person, true, false), Some("your day ended"));
    }

    #[test]
    fn an_end_of_day_request_saved_without_its_moment_ends_with_the_persons_day() {
        let r = StandingRequest::new("helpers", "", None, None, Until::EndOfDay, "", now());
        let mut person = nowhere();
        assert_eq!(request_ends(&r, &person, false, false), None, "no end of day known");
        person.end_of_day = Some(now() + mins(60));
        assert_eq!(request_ends(&r, &person, false, false), None);
        person.now = now() + mins(60);
        assert_eq!(request_ends(&r, &person, false, false), Some("your day ended"));
        // One made inside tonight's night waits for tomorrow's.
        let late =
            StandingRequest::new("helpers", "", None, None, Until::EndOfDay, "", now() + mins(90));
        person.now = now() + mins(120);
        assert_eq!(request_ends(&late, &person, false, false), None);
    }

    #[test]
    fn requests_end_when_their_condition_comes() {
        let made = |until| StandingRequest::new("helpers", "", None, None, until, "", now());
        let mut person = nowhere();
        assert_eq!(request_ends(&made(Until::Stop), &person, true, true), None);
        // Voice mode: ends when the session closes, or at once if none was open.
        person.voice_open = true;
        assert_eq!(request_ends(&made(Until::VoiceEnds), &person, true, false), None);
        assert_eq!(
            request_ends(&made(Until::VoiceEnds), &person, false, false),
            Some("voice mode ended")
        );
        person.voice_open = false;
        assert_eq!(
            request_ends(&made(Until::VoiceEnds), &person, true, false),
            Some("voice mode ended")
        );
        // Back at the desk: only after being away from it.
        person.at_desk = true;
        assert_eq!(request_ends(&made(Until::BackAtDesk), &person, false, false), None);
        assert_eq!(
            request_ends(&made(Until::BackAtDesk), &person, false, true),
            Some("you're back at your desk")
        );
        // A time.
        let at_four = made(Until::At { at: now() + mins(60) });
        assert_eq!(request_ends(&at_four, &person, false, false), None);
        person.now = now() + mins(60);
        assert_eq!(request_ends(&at_four, &person, false, false), Some("its time came"));
        // One already ended does not end again.
        let mut ended = made(Until::At { at: now() });
        ended.end("you asked me to stop", now());
        assert_eq!(request_ends(&ended, &person, false, false), None);
    }

    // ── Which request ──

    #[test]
    fn the_more_specific_request_wins_then_the_newest() {
        let everything = request("*", "", Some(Voice), now() + mins(3));
        let helpers = request("helpers", "", Some(Chat), now() + mins(1));
        let chipmunk = request("helpers", "brave chipmunk", Some(Call), now());
        let s = settings_with(vec![everything.clone(), helpers.clone(), chipmunk.clone()]);
        let id =
            |source: &str, about: &str| matching_request(&s, source, about).map(|r| r.id.clone());
        assert_eq!(id("helpers", "brave chipmunk"), Some(chipmunk.id.clone()));
        assert_eq!(id("helpers", "sordid pony"), Some(helpers.id.clone()));
        assert_eq!(id("mail", "Sam"), Some(everything.id.clone()));
        // Alike: the newest.
        let newer = request("helpers", "", Some(Voice), now() + mins(2));
        let s = settings_with(vec![helpers.clone(), newer.clone()]);
        assert_eq!(
            matching_request(&s, "helpers", "").map(|r| r.id.clone()),
            Some(newer.id.clone())
        );
        // An ended one never matches.
        let mut ended = newer;
        ended.end("you asked me to stop", now());
        let s = settings_with(vec![helpers.clone(), ended]);
        assert_eq!(matching_request(&s, "helpers", "").map(|r| r.id.clone()), Some(helpers.id));
    }

    #[test]
    fn a_requests_about_is_matched_as_whole_words() {
        let s = settings_with(vec![request("helpers", "Pony", Some(Voice), now())]);
        assert!(matching_request(&s, "helpers", "sordid pony").is_some());
        assert!(matching_request(&s, "helpers", "Sordid-Pony!").is_some());
        assert!(matching_request(&s, "helpers", "ponytail").is_none());
        assert!(matching_request(&s, "helpers", "").is_none());
        assert!(matching_request(&s, "mail", "pony").is_none());
        // An about of nothing but punctuation is no about at all.
        let s = settings_with(vec![request("helpers", "?!", Some(Voice), now())]);
        assert!(matching_request(&s, "helpers", "anything").is_some());
    }

    #[test]
    fn a_request_for_one_source_beats_one_for_every_source_about_the_same() {
        let everything = request("*", "Sam", Some(Voice), now() + mins(1));
        let mail = request("mail", "Sam", Some(Chat), now());
        let s = settings_with(vec![everything, mail.clone()]);
        assert_eq!(matching_request(&s, "mail", "Sam Jones").map(|r| r.id.clone()), Some(mail.id));
    }

    // ── Where it goes ──

    #[test]
    fn a_channel_can_be_used_only_when_it_is_there() {
        let p = nowhere();
        assert!(!p.can_use(Voice) && !p.can_use(Chat) && !p.can_use(Call));
        for c in [Desktop, Thread, Channel::Brief] {
            assert!(p.can_use(c), "{c:?}");
        }
        assert!(!p.can_use(Panel), "no panel to put a card on");
        assert!(with(|p| p.panel = true).can_use(Panel));
        assert!(!with(|p| p.panel = true).can_use(Email), "nothing sends a notice by mail yet");
        assert!(
            with(|p| {
                p.chat_ready = true;
                p.calls_allowed = true;
            })
            .can_use(Call)
        );
        let quiet = with(|p| {
            p.chat_ready = true;
            p.calls_allowed = true;
            p.quiet = true;
        });
        assert!(!quiet.can_use(Call), "never a call in quiet hours");
        assert!(!with(|p| p.calls_allowed = true).can_use(Call), "a call goes through the chat");
    }

    #[test]
    fn the_router_picks_voice_then_the_desk_then_the_phone_then_the_desktop() {
        let news = notice("helpers", Normal);
        let ask = asking("helpers", Normal);
        let everywhere = with(|p| {
            p.voice_open = true;
            p.at_desk = true;
            p.chat_ready = true;
        });
        assert_eq!(auto_channel(&news, &everywhere, false), Voice);
        let desk = with(|p| {
            p.at_desk = true;
            p.panel = true;
            p.chat_ready = true;
        });
        assert_eq!(auto_channel(&news, &desk, false), Desktop);
        assert_eq!(auto_channel(&ask, &desk, false), Panel);
        assert_eq!(auto_channel(&news, &desk, true), Chat, "away: not the desk");
        let quiet = with(|p| {
            p.voice_open = true;
            p.quiet = true;
            p.chat_ready = true;
        });
        assert_eq!(auto_channel(&news, &quiet, false), Chat);
        assert_eq!(auto_channel(&news, &nowhere(), false), Desktop);
        assert_eq!(auto_channel(&ask, &with(|p| p.panel = true), false), Panel);
    }

    #[test]
    fn feedback_on_the_persons_own_action_gets_nothing_whatever_was_asked() {
        let s = settings_with(vec![request("*", "", Some(Voice), now())]);
        let p = plan(&notice("app", High), &[], &with(|p| p.voice_open = true), &s, 0);
        assert_eq!(p, Plan { why: "feedback on your own action".into(), ..Plan::default() });
    }

    #[test]
    fn a_muted_source_gets_nothing_more_unless_a_request_asks_for_it() {
        let muted =
            SourcePref { source: "helpers".into(), urgency: None, channel: None, muted: true };
        let mut s = settings_with(Vec::new());
        s.prefs.push(muted.clone());
        let p = plan(&notice("helpers", Critical), &[], &with(|p| p.voice_open = true), &s, 0);
        assert_eq!(p, Plan { why: "you muted this source".into(), ..Plan::default() });

        let mut s = settings_with(vec![request("helpers", "", Some(Voice), now())]);
        s.prefs.push(muted);
        let p = plan(&notice("helpers", Critical), &[], &with(|p| p.voice_open = true), &s, 0);
        assert_eq!(p.channels, vec![Voice], "the explicit request wins: {p:?}");
    }

    #[test]
    fn a_request_for_every_source_does_not_unmute_a_muted_one() {
        let muted =
            SourcePref { source: "helpers".into(), urgency: None, channel: None, muted: true };
        let voice = with(|p| p.voice_open = true);
        let mut s = settings_with(vec![request("*", "", Some(Voice), now())]);
        s.prefs.push(muted.clone());
        let p = plan(&notice("helpers", Critical), &[], &voice, &s, 0);
        assert_eq!(p, Plan { why: "you muted this source".into(), ..Plan::default() });
        // Nor one for every source about this very thing.
        let mut s = settings_with(vec![request("*", "brave chipmunk", Some(Voice), now())]);
        s.prefs.push(muted.clone());
        let chipmunk = notice("helpers", Normal).with_about("brave chipmunk");
        assert!(plan(&chipmunk, &[], &voice, &s, 0).channels.is_empty());
        // A request naming the source still does, even beside a more
        // specific one for every source, which is passed over.
        let mut s = settings_with(vec![
            request("*", "brave chipmunk", Some(Voice), now() + mins(1)),
            request("helpers", "", Some(Chat), now()),
        ]);
        s.prefs.push(muted);
        let person = with(|p| {
            p.voice_open = true;
            p.chat_ready = true;
        });
        assert_eq!(plan(&chipmunk, &[], &person, &s, 0).channels, vec![Chat]);
        // The other sources still hear the request for every source.
        assert_eq!(plan(&notice("mail", Normal), &[], &person, &s, 0).channels, vec![Voice]);
    }

    #[test]
    fn only_a_request_naming_the_source_is_matched_as_named() {
        let everything = request("*", "", Some(Voice), now() + mins(1));
        let helpers = request("helpers", "", Some(Chat), now());
        let s = settings_with(vec![everything.clone(), helpers.clone()]);
        assert_eq!(
            matching_named_request(&s, "helpers", "").map(|r| r.id.clone()),
            Some(helpers.id)
        );
        assert_eq!(matching_named_request(&s, "mail", "").map(|r| r.id.clone()), None);
        assert_eq!(matching_request(&s, "mail", "").map(|r| r.id.clone()), Some(everything.id));
    }

    #[test]
    fn a_standing_request_adds_nothing_its_legacy_path_already_did() {
        let s = settings_with(vec![request("jobs", "", Some(Chat), now())]);
        let p = plan(&notice("jobs", Normal), &[Chat], &chat_ready(), &s, 0);
        assert!(p.channels.is_empty());
        assert_eq!(p.hold, Hold::No);
        let p = plan(&notice("jobs", Normal), &[Desktop], &chat_ready(), &s, 0);
        assert_eq!(p.channels, vec![Chat]);
        assert!(p.why.starts_with("you asked for"));
    }

    #[test]
    fn a_requested_channel_that_cannot_reach_them_falls_back_to_the_routers_pick() {
        let mut s = settings_with(vec![request("helpers", "", Some(Voice), now())]);
        let n = notice("helpers", Normal);
        assert_eq!(plan(&n, &[], &with(|p| p.at_desk = true), &s, 0).channels, vec![Desktop]);
        assert_eq!(plan(&n, &[], &chat_ready(), &s, 0).channels, vec![Chat]);
        let p = plan(&n, &[], &nowhere(), &s, 0);
        assert_eq!(p.channels, vec![Desktop]);
        assert!(p.why.ends_with("voice can't reach you now"), "{}", p.why);
        let ask = asking("helpers", Normal);
        let desk = with(|p| {
            p.at_desk = true;
            p.panel = true;
        });
        assert_eq!(plan(&ask, &[], &desk, &s, 0).channels, vec![Panel]);
        // ...or to the channel chosen for the source, when that can.
        s.prefs.push(pref("helpers", None, Some(Chat)));
        let desk_and_chat = with(|p| {
            p.at_desk = true;
            p.chat_ready = true;
        });
        assert_eq!(plan(&n, &[], &desk_and_chat, &s, 0).channels, vec![Chat]);
    }

    #[test]
    fn a_request_without_a_channel_uses_the_sources_chosen_one() {
        let mut s = settings_with(vec![request("helpers", "", None, now())]);
        s.prefs.push(pref("helpers", None, Some(Chat)));
        let person = with(|p| {
            p.at_desk = true;
            p.chat_ready = true;
        });
        assert_eq!(plan(&notice("helpers", Normal), &[], &person, &s, 0).channels, vec![Chat]);
        // With none chosen either, the router's own pick.
        let s = settings_with(vec![request("helpers", "", None, now())]);
        assert_eq!(plan(&notice("helpers", Normal), &[], &person, &s, 0).channels, vec![Desktop]);
    }

    #[test]
    fn with_no_panel_a_notice_with_answers_goes_to_the_desktop_or_the_chat() {
        let ask = asking("helpers", High);
        let s = NoticeSettings::default();
        assert_eq!(auto_channel(&ask, &nowhere(), false), Desktop);
        assert_eq!(plan(&ask, &[], &nowhere(), &s, 0).channels, vec![Desktop]);
        assert_eq!(plan(&ask, &[], &chat_ready(), &s, 0).channels, vec![Chat]);
        // At a desk with no panel (the service never says so: at the desk
        // means a desk is there to ask), still not a card nobody can show.
        assert_eq!(auto_channel(&ask, &with(|p| p.at_desk = true), false), Desktop);
        // With one, the card.
        let desk = with(|p| {
            p.at_desk = true;
            p.panel = true;
        });
        assert_eq!(plan(&ask, &[], &desk, &s, 0).channels, vec![Panel]);
    }

    #[test]
    fn a_requested_panel_or_email_that_cannot_carry_the_notice_falls_back_to_the_routers_pick() {
        let desk = with(|p| {
            p.at_desk = true;
            p.panel = true;
        });
        let news = notice("helpers", Normal);
        let ask = asking("helpers", Normal);
        // The panel for news: a card with nothing to press is not made.
        let s = settings_with(vec![request("helpers", "", Some(Panel), now())]);
        let p = plan(&news, &[], &desk, &s, 0);
        assert_eq!(p.channels, vec![Desktop]);
        assert!(p.why.ends_with("panel can't carry this one"), "{}", p.why);
        assert_eq!(plan(&news, &[], &chat_ready(), &s, 0).channels, vec![Chat]);
        // ...but a question goes on it, when there is a panel.
        assert_eq!(plan(&ask, &[], &desk, &s, 0).channels, vec![Panel]);
        let p = plan(&ask, &[], &chat_ready(), &s, 0);
        assert_eq!(p.channels, vec![Chat]);
        assert!(p.why.ends_with("panel can't reach you now"), "{}", p.why);
        // Email is never sent.
        let s = settings_with(vec![request("helpers", "", Some(Email), now())]);
        assert_eq!(plan(&news, &[], &chat_ready(), &s, 0).channels, vec![Chat]);
        assert_eq!(plan(&news, &[], &nowhere(), &s, 0).channels, vec![Desktop]);
        // The same for a source's chosen channel.
        let mut s = NoticeSettings::default();
        s.prefs.push(pref("helpers", None, Some(Panel)));
        let p = plan(&news, &[], &chat_ready(), &s, 0);
        assert_eq!(p.channels, vec![Chat]);
        assert_eq!(p.why, "the best place to reach you now");
        assert_eq!(plan(&ask, &[], &with(|p| p.panel = true), &s, 0).channels, vec![Panel]);
        s.prefs[0].channel = Some(Email);
        assert_eq!(plan(&news, &[], &nowhere(), &s, 0).channels, vec![Desktop]);
        // Away, with a request for the panel, a notice that needs them is
        // not left on a card nobody can show.
        let mut s = away_settings();
        s.add(request("helpers", "", Some(Panel), now()));
        assert_eq!(plan(&asking("helpers", High), &[], &chat_ready(), &s, 0).channels, vec![Chat]);
    }

    #[test]
    fn quiet_hours_keep_voice_for_what_is_critical() {
        let s = settings_with(vec![request("helpers", "", Some(Voice), now())]);
        let quiet = with(|p| {
            p.voice_open = true;
            p.quiet = true;
            p.chat_ready = true;
        });
        for urgency in [Low, Normal, High] {
            let p = plan(&notice("helpers", urgency), &[], &quiet, &s, 0);
            assert_eq!(p.channels, vec![Chat], "{urgency:?} is not said aloud: to the chat");
            assert_eq!(p.hold, Hold::No);
        }
        let p = plan(&notice("helpers", Critical), &[], &quiet, &s, 0);
        assert_eq!(p.channels, vec![Voice], "critical is still said");
        assert!(p.escalate);
    }

    #[test]
    fn a_request_for_every_source_covers_each_one() {
        let s = settings_with(vec![request("*", "", Some(Chat), now())]);
        for source in ["mail", "calendar", "helpers", "other"] {
            let p = plan(&notice(source, Normal), &[Desktop], &chat_ready(), &s, 0);
            assert_eq!(p.channels, vec![Chat], "{source}");
        }
    }

    #[test]
    fn the_most_specific_request_decides_the_channel() {
        let s = settings_with(vec![
            request("*", "", Some(Desktop), now() + mins(2)),
            request("helpers", "", Some(Chat), now() + mins(1)),
            request("helpers", "brave chipmunk", Some(Voice), now()),
        ]);
        let person = with(|p| {
            p.voice_open = true;
            p.chat_ready = true;
        });
        let chipmunk = notice("helpers", Normal).with_about("brave chipmunk");
        assert_eq!(plan(&chipmunk, &[], &person, &s, 0).channels, vec![Voice]);
        let pony = notice("helpers", Normal).with_about("sordid pony");
        assert_eq!(plan(&pony, &[], &person, &s, 0).channels, vec![Chat]);
        assert_eq!(plan(&notice("mail", Normal), &[], &person, &s, 0).channels, vec![Desktop]);
    }

    #[test]
    fn a_requests_urgency_beats_the_sources_and_the_notices_own() {
        let mut r = request("helpers", "", Some(Chat), now());
        r.urgency = Some(Critical);
        let mut s = settings_with(vec![r]);
        s.prefs.push(pref("helpers", Some(Low), None));
        assert!(plan(&notice("helpers", Normal), &[], &chat_ready(), &s, 0).escalate);
    }

    #[test]
    fn away_sends_what_needs_them_to_voice_then_chat_then_desktop() {
        let s = away_settings();
        let voice_and_chat = with(|p| {
            p.voice_open = true;
            p.chat_ready = true;
        });
        for urgency in [High, Critical] {
            let n = notice("calendar", urgency);
            assert_eq!(plan(&n, &[Desktop], &voice_and_chat, &s, 0).channels, vec![Voice]);
            assert_eq!(plan(&n, &[Desktop], &chat_ready(), &s, 0).channels, vec![Chat]);
            assert_eq!(plan(&n, &[], &nowhere(), &s, 0).channels, vec![Desktop]);
            assert!(
                plan(&n, &[Desktop], &nowhere(), &s, 0).channels.is_empty(),
                "the desktop had it"
            );
            assert_eq!(plan(&n, &[], &nowhere(), &s, 0).escalate, urgency == Critical);
        }
        // In quiet hours only what is critical is said aloud.
        let quiet = with(|p| {
            p.voice_open = true;
            p.chat_ready = true;
            p.quiet = true;
        });
        assert_eq!(plan(&notice("calendar", High), &[], &quiet, &s, 0).channels, vec![Chat]);
        assert_eq!(plan(&notice("health", Critical), &[], &quiet, &s, 0).channels, vec![Voice]);
    }

    #[test]
    fn away_batches_news_and_keeps_the_rest_for_their_return() {
        let mut s = away_settings();
        let p = plan(&notice("mail", Normal), &[Desktop], &chat_ready(), &s, 0);
        assert_eq!((p.channels.is_empty(), p.hold), (true, Hold::Batch));
        let p = plan(&notice("feed", Low), &[Desktop], &chat_ready(), &s, 0);
        assert_eq!((p.channels.is_empty(), p.hold), (true, Hold::Brief));
        // Away that has run out is not away.
        s.away.as_mut().unwrap().until = Some(now());
        let p = plan(&notice("mail", Normal), &[Desktop], &chat_ready(), &s, 0);
        assert_eq!(p, Plan { why: "delivered as before".into(), ..Plan::default() });
    }

    #[test]
    fn a_standing_request_beats_being_away() {
        let mut s = away_settings();
        s.add(request("mail", "", Some(Chat), now()));
        let p = plan(&notice("mail", Normal), &[Desktop], &chat_ready(), &s, 0);
        assert_eq!(p.channels, vec![Chat]);
        assert_eq!(p.hold, Hold::No);
    }

    #[test]
    fn the_sources_chosen_urgency_counts_while_away() {
        let mut s = away_settings();
        s.prefs.push(pref("mail", Some(High), None));
        assert_eq!(
            plan(&notice("mail", Normal), &[Desktop], &chat_ready(), &s, 0).channels,
            vec![Chat]
        );
        s.prefs[0].urgency = Some(Low);
        assert_eq!(
            plan(&notice("mail", Normal), &[Desktop], &chat_ready(), &s, 0).hold,
            Hold::Brief
        );
    }

    #[test]
    fn a_legacy_notice_stays_as_it_was_whatever_the_source_prefers() {
        let mut s = NoticeSettings::default();
        s.prefs.push(pref("mail", Some(Critical), Some(Voice)));
        let everywhere = with(|p| {
            p.voice_open = true;
            p.chat_ready = true;
            p.at_desk = true;
        });
        let p = plan(&notice("mail", Normal), &[Desktop], &everywhere, &s, 0);
        assert_eq!(p, Plan { why: "delivered as before".into(), ..Plan::default() });
        // Marked legacy with no channel named is the same.
        let mut n = notice("calendar", Critical);
        n.legacy = true;
        let p = plan(&n, &[], &everywhere, &NoticeSettings::default(), 0);
        assert!(p.channels.is_empty() && !p.escalate);
    }

    #[test]
    fn a_legacy_notice_escalates_only_when_the_person_made_it_critical() {
        // A medication reminder is critical by its source's default.
        let dose = || {
            let mut n = notice("health", Critical).with_key("dose:med-1:1764774000");
            n.legacy = true;
            n
        };
        // Away: sent to the phone as something that needs them, but not
        // escalated to a call on the source's default alone.
        let s = away_settings();
        let p = plan(&dose(), &[Desktop], &chat_ready(), &s, 0);
        assert_eq!(p.channels, vec![Chat]);
        assert!(!p.escalate, "{p:?}");
        // Nor under a standing request that leaves its urgency alone.
        let asked = settings_with(vec![request("health", "", Some(Chat), now())]);
        let p = plan(&dose(), &[Desktop], &chat_ready(), &asked, 0);
        assert_eq!(p.channels, vec![Chat]);
        assert!(!p.escalate, "{p:?}");
        // The person's own choice of critical does.
        let mut s = away_settings();
        s.prefs.push(pref("health", Some(Critical), None));
        assert!(plan(&dose(), &[Desktop], &chat_ready(), &s, 0).escalate);
        let mut r = request("health", "", Some(Chat), now());
        r.urgency = Some(Critical);
        assert!(plan(&dose(), &[Desktop], &chat_ready(), &settings_with(vec![r]), 0).escalate);
        // A request that lowers it beats the source's choice.
        let mut r = request("health", "", Some(Chat), now());
        r.urgency = Some(High);
        let mut s = settings_with(vec![r]);
        s.prefs.push(pref("health", Some(Critical), None));
        assert!(!plan(&dose(), &[Desktop], &chat_ready(), &s, 0).escalate);
        // Delivered by today's path with only the channels said is the same.
        let fresh = notice("health", Critical);
        assert!(!plan(&fresh, &[Desktop], &chat_ready(), &away_settings(), 0).escalate);
        // A new source's own critical notice still escalates.
        assert!(plan(&fresh, &[], &chat_ready(), &away_settings(), 0).escalate);
    }

    #[test]
    fn a_new_sources_low_notice_waits_for_the_brief() {
        let p = plan(
            &notice("helpers", Low),
            &[],
            &with(|p| p.voice_open = true),
            &NoticeSettings::default(),
            0,
        );
        assert_eq!((p.channels.is_empty(), p.hold), (true, Hold::Brief));
    }

    #[test]
    fn a_new_sources_notice_goes_where_the_router_picks() {
        let s = NoticeSettings::default();
        let n = notice("helpers", Normal);
        let voice_at_desk = with(|p| {
            p.voice_open = true;
            p.at_desk = true;
        });
        assert_eq!(plan(&n, &[], &voice_at_desk, &s, 0).channels, vec![Voice]);
        assert_eq!(plan(&n, &[], &with(|p| p.at_desk = true), &s, 0).channels, vec![Desktop]);
        assert_eq!(plan(&n, &[], &chat_ready(), &s, 0).channels, vec![Chat]);
        let p = plan(&n, &[], &nowhere(), &s, 0);
        assert_eq!(p.channels, vec![Desktop]);
        assert!(!p.escalate);
        assert_eq!(p.why, "the best place to reach you now");
    }

    #[test]
    fn a_new_sources_notice_goes_to_the_chat_or_the_desk_in_quiet_hours() {
        let s = NoticeSettings::default();
        let n = notice("helpers", High);
        let quiet_chat = with(|p| {
            p.voice_open = true;
            p.quiet = true;
            p.chat_ready = true;
        });
        let p = plan(&n, &[], &quiet_chat, &s, 0);
        assert_eq!(p.channels, vec![Chat]);
        assert_eq!(p.why, "quiet hours: not said aloud");
        let quiet_alone = with(|p| {
            p.voice_open = true;
            p.quiet = true;
        });
        assert_eq!(plan(&n, &[], &quiet_alone, &s, 0).channels, vec![Desktop]);
        let quiet_at_desk = with(|p| {
            p.voice_open = true;
            p.quiet = true;
            p.at_desk = true;
            p.chat_ready = true;
        });
        assert_eq!(
            plan(&n, &[], &quiet_at_desk, &s, 0).channels,
            vec![Desktop],
            "at the desk, the desk"
        );
        let p = plan(&notice("helpers", Critical), &[], &quiet_alone, &s, 0);
        assert_eq!(p.channels, vec![Voice]);
        assert!(p.escalate);
    }

    #[test]
    fn over_the_hourly_limit_what_would_interrupt_is_batched() {
        let s = NoticeSettings::default();
        let limit = s.limit_per_hour;
        let n = notice("helpers", Normal);
        let p = plan(&n, &[], &chat_ready(), &s, limit);
        assert_eq!((p.channels.is_empty(), p.hold), (true, Hold::Batch));
        assert_eq!(plan(&n, &[], &chat_ready(), &s, limit - 1).channels, vec![Chat]);
        // The desktop does not interrupt, so it is not held back.
        assert_eq!(plan(&n, &[], &nowhere(), &s, limit).channels, vec![Desktop]);
        // The panel does.
        let ask = asking("helpers", Normal);
        let desk = with(|p| {
            p.at_desk = true;
            p.panel = true;
        });
        assert_eq!(plan(&ask, &[], &desk, &s, limit).hold, Hold::Batch);
        // What needs them is never held back.
        assert_eq!(
            plan(&notice("helpers", High), &[], &chat_ready(), &s, limit).channels,
            vec![Chat]
        );
        // A limit of zero is none.
        let unlimited = NoticeSettings { limit_per_hour: 0, ..NoticeSettings::default() };
        assert_eq!(plan(&n, &[], &chat_ready(), &unlimited, 1000).channels, vec![Chat]);
        // Nor does it apply to what the person asked for.
        let asked = settings_with(vec![request("helpers", "", Some(Chat), now())]);
        assert_eq!(plan(&n, &[], &chat_ready(), &asked, 1000).channels, vec![Chat]);
    }

    #[test]
    fn a_new_source_uses_the_channel_chosen_for_it_when_it_can() {
        let mut s = NoticeSettings::default();
        s.prefs.push(pref("helpers", None, Some(Chat)));
        let desk_and_chat = with(|p| {
            p.at_desk = true;
            p.chat_ready = true;
        });
        let p = plan(&notice("helpers", Normal), &[], &desk_and_chat, &s, 0);
        assert_eq!(p.channels, vec![Chat]);
        assert_eq!(p.why, "where you chose for this source");
        // Not when it cannot reach them.
        assert_eq!(
            plan(&notice("helpers", Normal), &[], &with(|p| p.at_desk = true), &s, 0).channels,
            vec![Desktop]
        );
        // Nor voice in quiet hours.
        s.prefs[0].channel = Some(Voice);
        let quiet = with(|p| {
            p.voice_open = true;
            p.quiet = true;
            p.chat_ready = true;
        });
        assert_eq!(plan(&notice("helpers", Normal), &[], &quiet, &s, 0).channels, vec![Chat]);
    }

    #[test]
    fn critical_escalates_wherever_it_went_first() {
        let s = NoticeSettings::default();
        assert!(plan(&notice("helpers", Critical), &[], &nowhere(), &s, 0).escalate);
        assert!(!plan(&notice("helpers", High), &[], &nowhere(), &s, 0).escalate);
        let asked = settings_with(vec![request("helpers", "", Some(Chat), now())]);
        assert!(plan(&notice("helpers", Critical), &[], &chat_ready(), &asked, 0).escalate);
        assert!(plan(&notice("helpers", Critical), &[], &nowhere(), &away_settings(), 0).escalate);
    }

    #[test]
    fn a_must_reach_notice_escalates_desktop_then_chat_then_call() {
        let mut n = notice("health", Critical);
        let person = with(|p| {
            p.chat_ready = true;
            p.calls_allowed = true;
        });
        assert_eq!(next_escalation(&n, &person), Some(Desktop));
        n.delivered(Desktop, true, "", now());
        assert_eq!(next_escalation(&n, &person), Some(Chat));
        n.delivered(Chat, false, "no chat", now());
        assert_eq!(next_escalation(&n, &person), Some(Chat), "a failed try is tried again");
        n.delivered(Chat, true, "", now());
        assert_eq!(next_escalation(&n, &person), Some(Call));
        n.delivered(Call, true, "", now());
        assert_eq!(next_escalation(&n, &person), None);
        // Without a chat there is nowhere past the desktop.
        let mut n = notice("health", Critical);
        n.delivered(Desktop, true, "", now());
        assert_eq!(next_escalation(&n, &nowhere()), None);
    }

    #[test]
    fn a_phone_with_notifications_comes_after_the_desktop_and_before_the_chat() {
        let mut n = notice("health", Critical);
        let person = with(|p| {
            p.phone = true;
            p.chat_ready = true;
            p.calls_allowed = true;
        });
        n.delivered(Desktop, true, "", now());
        assert_eq!(next_escalation(&n, &person), Some(Push));
        n.delivered(Push, true, "", now());
        assert_eq!(next_escalation(&n, &person), Some(Chat));
        // A phone alone can still be rung.
        let phone_only = with(|p| {
            p.phone = true;
            p.calls_allowed = true;
        });
        let mut n = notice("health", Critical);
        n.delivered(Desktop, true, "", now());
        n.delivered(Push, true, "", now());
        assert_eq!(next_escalation(&n, &phone_only), Some(Call));
    }

    #[test]
    fn the_router_reaches_a_phone_by_its_notifications_when_it_has_them() {
        let news = notice("helpers", Normal);
        let ask = asking("helpers", Normal);
        let phone = with(|p| p.phone = true);
        assert_eq!(auto_channel(&news, &phone, false), Push);
        assert_eq!(auto_channel(&ask, &phone, false), Push, "the app opens on the question");
        let both = with(|p| {
            p.phone = true;
            p.chat_ready = true;
        });
        assert_eq!(auto_channel(&news, &both, false), Push);
        assert_eq!(auto_channel(&ask, &both, false), Chat, "a reply in the chat answers it");
        let at_desk = with(|p| {
            p.phone = true;
            p.at_desk = true;
        });
        assert_eq!(auto_channel(&news, &at_desk, false), Desktop, "at the desk: the desk");
    }

    #[test]
    fn what_reaches_the_desktop_reaches_the_phone_while_they_are_away_from_the_desk() {
        let s = NoticeSettings::default();
        let n = notice("mail", Normal);
        let phone = with(|p| p.phone = true);
        let p = plan(&n, &[Desktop], &phone, &s, 0);
        assert_eq!(p.channels, vec![Push]);
        assert_eq!(p.hold, Hold::No);
        // At the desk, or with the app open on the phone in their hand, the
        // desktop is the whole of it, as before.
        let at_desk = with(|p| {
            p.phone = true;
            p.at_desk = true;
        });
        assert!(plan(&n, &[Desktop], &at_desk, &s, 0).channels.is_empty());
        let in_hand = with(|p| {
            p.phone = true;
            p.on_phone = true;
        });
        assert!(plan(&n, &[Desktop], &in_hand, &s, 0).channels.is_empty());
        // No phone set up: exactly as before.
        assert_eq!(
            plan(&n, &[Desktop], &nowhere(), &s, 0),
            Plan { why: "delivered as before".into(), ..Plan::default() }
        );
        // Pushed already, it is not pushed twice.
        assert!(plan(&n, &[Desktop, Push], &phone, &s, 0).channels.is_empty());
        // Only good to know: the desktop has it.
        assert!(plan(&notice("mail", Low), &[Desktop], &phone, &s, 0).channels.is_empty());
        // Quiet hours: not unless it must reach them.
        let night = with(|p| {
            p.phone = true;
            p.quiet = true;
        });
        assert!(plan(&n, &[Desktop], &night, &s, 0).channels.is_empty());
        assert_eq!(plan(&notice("mail", Critical), &[Desktop], &night, &s, 0).channels, vec![Push]);
        // Said in a voice session, or sent to their chat already: enough.
        let talking = with(|p| {
            p.phone = true;
            p.voice_open = true;
        });
        assert!(plan(&n, &[Desktop], &talking, &s, 0).channels.is_empty());
        assert!(plan(&n, &[Desktop, Chat], &phone, &s, 0).channels.is_empty());
        // A muted source is not pushed either.
        let mut muted = NoticeSettings::default();
        muted.prefs.push(SourcePref {
            source: "mail".into(),
            urgency: None,
            channel: None,
            muted: true,
        });
        assert!(plan(&n, &[Desktop], &phone, &muted, 0).channels.is_empty());
    }

    #[test]
    fn asking_for_the_phone_lands_wherever_the_phone_is_reached() {
        let n = notice("helpers", Normal);
        let push = settings_with(vec![request("helpers", "", Some(Push), now())]);
        assert_eq!(plan(&n, &[], &chat_ready(), &push, 0).channels, vec![Chat]);
        assert_eq!(plan(&n, &[], &with(|p| p.phone = true), &push, 0).channels, vec![Push]);
        let chat = settings_with(vec![request("helpers", "", Some(Chat), now())]);
        assert_eq!(plan(&n, &[], &with(|p| p.phone = true), &chat, 0).channels, vec![Push]);
    }

    #[test]
    fn a_call_nobody_picks_up_is_not_rung_forever() {
        let person = with(|p| {
            p.chat_ready = true;
            p.calls_allowed = true;
        });
        let mut n = notice("helpers", Critical);
        n.delivered(Desktop, true, "", now());
        n.delivered(Chat, true, "", now());
        n.delivered(Call, false, "written in your chat instead: no answer", now());
        assert_eq!(next_escalation(&n, &person), Some(Call), "rung once more");
        n.delivered(Call, false, "written in your chat instead: no answer", now() + mins(10));
        assert_eq!(next_escalation(&n, &person), None, "then left alone");
        // A chat that would not take it is passed over for a call.
        let mut n = notice("helpers", Critical);
        n.delivered(Desktop, true, "", now());
        for _ in 0..ESCALATION_TRIES {
            n.delivered(Chat, false, "the link is down", now());
        }
        assert_eq!(next_escalation(&n, &person), Some(Call));
    }

    // ── Words ──

    #[test]
    fn the_spoken_line_says_who_then_what_then_the_options() {
        let n = Notice::new(
            "helpers",
            "Paseo · brave chipmunk",
            "wants to run **migrations** on [prod](https://x.example)",
            High,
            now(),
        )
        .with_answers(
            vec![NoticeAnswer::new("Allow", "allow"), NoticeAnswer::new("Deny", "deny")],
            Some(1),
        );
        assert_eq!(
            spoken_line(&n),
            "Paseo · brave chipmunk: wants to run migrations on prod. Your options: Allow, Deny. I'd say Deny."
        );
        let named = Notice::new("jobs", "Research", "Research is ready", Normal, now());
        assert_eq!(spoken_line(&named), "Research is ready.", "the title is not said twice");
        let asked = Notice::new("mail", "Sam", "Lunch?", Normal, now());
        assert_eq!(spoken_line(&asked), "Sam: Lunch?");
    }

    #[test]
    fn the_chat_line_keeps_a_plain_title_bold() {
        let n = Notice::new(
            "helpers",
            "Paseo · brave chipmunk",
            "Finished saved filters.",
            Normal,
            now(),
        );
        assert_eq!(chat_line(&n), "**Paseo · brave chipmunk**: Finished saved filters.");
        let untitled = Notice::new("helpers", "", "Finished.", Normal, now());
        assert_eq!(chat_line(&untitled), "Finished.");
        let wordless = Notice::new("jobs", "Research is ready", "", Normal, now());
        assert_eq!(chat_line(&wordless), "**Research is ready**");
    }

    #[test]
    fn the_chat_line_shows_a_strangers_markdown_as_written() {
        let n = Notice::new(
            "mail",
            "*Sam* [boss](https://evil.example)",
            "Click <a href=\"x\">here</a>\n# now",
            Normal,
            now(),
        )
        .with_answers(
            vec![NoticeAnswer::new("- Yes", "yes"), NoticeAnswer::new("No_thanks\n> quoted", "no")],
            Some(0),
        );
        assert_eq!(
            chat_line(&n),
            "**\\*Sam\\* \\[boss\\]\\(https://evil.example\\)**: Click \\<a href=\"x\"\\>here\\</a\\> \\# now\n\n\
             - \\- Yes (recommended)\n- No\\_thanks \\> quoted\n\nReply with your answer."
        );
    }

    #[test]
    fn every_markdown_character_is_escaped_and_nothing_else() {
        assert_eq!(escape_markdown(r"\*_`[]()#+-!<>|~"), r"\\\*\_\`\[\]\(\)\#\+\-\!\<\>\|\~");
        let plain_words = "Café · 3.5 km, 50% off: «ok» & done";
        assert_eq!(escape_markdown(plain_words), plain_words);
        assert_eq!(escape_markdown(""), "");
    }

    #[test]
    fn while_you_were_out_puts_what_needs_them_first() {
        let mut log = NoticeLog::default();
        assert_eq!(away_digest(&log, now()), None);
        let mut before = notice("mail", Normal);
        before.created_at = now() - mins(1);
        log.push(before);
        log.push(Notice::new("app", "Files", "A file could not be added", Low, now()));
        assert_eq!(
            away_digest(&log, now()),
            None,
            "only what came since, and never the person's own"
        );
        log.push(
            Notice::new(
                "helpers",
                "Paseo · brave chipmunk",
                "wants to run\nmigrations",
                High,
                now(),
            )
            .with_answers(vec![NoticeAnswer::new("Allow", "allow")], Some(0)),
        );
        for (title, text) in [("Sam", "Lunch?"), ("Ann", "Hi")] {
            let mut mail = Notice::new("mail", title, text, Normal, now());
            mail.legacy = true;
            log.push(mail);
        }
        let mut reminder = Notice::new("calendar", "Standup", "Starts in 5 minutes", High, now());
        reminder.legacy = true;
        log.push(reminder);
        assert_eq!(
            away_digest(&log, now()).unwrap(),
            "1 needs you: wants to run migrations (Paseo · brave chipmunk). Also: Mail: 2, Calendar: 1."
        );
    }

    #[test]
    fn words_compare_across_contractions_quotes_and_accents() {
        assert_eq!(normalize_words("Don't"), "dont");
        assert_eq!(normalize_words("Don\u{2019}t"), "dont");
        assert_eq!(normalize_words("don\u{2018}t"), "dont");
        assert_eq!(normalize_words("don\u{02bc}t"), "dont");
        assert_eq!(
            normalize_words("\u{201c}Merge it,\u{201d} she said\u{2026}"),
            "merge it she said"
        );
        assert_eq!(normalize_words("  auto-save \u{2014} now!  "), "auto save now");
        assert_eq!(normalize_words("Caf\u{e9}"), "caf\u{e9}");
        assert_eq!(
            normalize_words("Cafe\u{301}"),
            "caf\u{e9}",
            "a separate accent joins its letter"
        );
        assert_ne!(normalize_words("caf\u{e9}"), normalize_words("cafe"), "accents are kept");
        assert_eq!(normalize_words("\u{c9}COLE"), "\u{e9}cole");
        assert_eq!(
            normalize_words(
                "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947} \u{926}\u{941}\u{928}\u{93f}\u{92f}\u{93e}\u{964}"
            ),
            "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947} \u{926}\u{941}\u{928}\u{93f}\u{92f}\u{93e}",
            "a script's own marks stay in the word; its full stop is a space"
        );
        assert_eq!(
            normalize_words("\u{4f60}\u{597d}\u{ff0c}\u{4e16}\u{754c}\u{3002}"),
            "\u{4f60}\u{597d} \u{4e16}\u{754c}"
        );
        assert_eq!(normalize_words("ok \u{1f44d}\u{1f3fd}"), "ok");
        assert_eq!(normalize_words("auto\u{ad}save"), "autosave");
        assert_eq!(normalize_words("\u{bf}Qu\u{e9}?"), "qu\u{e9}");
        assert_eq!(
            normalize_words("x\u{b2}"),
            "x\u{b2}",
            "a digit in a symbol block is still a digit"
        );
        assert_eq!(normalize_words("?! \u{2026}"), "");
    }

    #[test]
    fn the_persons_words_are_theirs_however_the_recogniser_wrote_them() {
        assert!(own_words("don't merge yet", "Tell the pony: dont merge yet."));
        assert!(own_words("Don\u{2019}t merge", "tell it don't merge"));
        assert!(own_words("ship it to Jos\u{e9}", "please ship it to jose\u{301} today"));
        assert!(
            !own_words("ship it to Jos\u{e9}", "please ship it to Jose today"),
            "an accent is part of the name"
        );
        assert!(!own_words("merge", "it will emerge later"), "whole words only");
        assert!(!own_words("!!!", "anything at all"));
        assert!(!own_words("merge", ""));
    }

    #[test]
    fn a_recogniser_is_sure_enough_at_the_threshold_or_when_it_says_nothing() {
        assert!(sure_enough(None));
        assert!(sure_enough(Some(f32::NAN)));
        assert!(sure_enough(Some(MIN_HEARD_CONFIDENCE)));
        assert!(sure_enough(Some(0.99)));
        assert!(!sure_enough(Some(MIN_HEARD_CONFIDENCE - 0.01)));
        assert!(!sure_enough(Some(0.0)));
    }

    #[test]
    fn plain_text_has_no_markdown_left() {
        assert_eq!(
            plain("**Done**: see [the PR](https://x.example/1) `now`\n\n# next"),
            "Done: see the PR now next"
        );
        assert_eq!(plain("an [unclosed bracket"), "an unclosed bracket");
        assert_eq!(plain("[label] (not a link)"), "label (not a link)");
    }

    #[test]
    fn clip_cuts_on_a_character_with_an_ellipsis() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}", 4), "\u{e9}\u{e9}\u{e9}\u{2026}");
    }
}
