//! A browser that typed the password, and how long that counts for.
//!
//! Two secrets per session, for two different holders:
//!
//! * **The cookie** (`__Host-jatayu`) is HttpOnly, so the page's own
//!   script never sees it, and SameSite=Strict, so no other site's page can
//!   make the browser send it. It carries every API call.
//! * **The media token** is in the page's memory and in the addresses of
//!   pictures, attachments and message bodies (`/m/<token>/v1/...`). It
//!   exists because a mail body is drawn in a sandboxed frame with an opaque
//!   origin, and a browser sends no SameSite cookie for what that frame
//!   loads. It is good only for reading media -- see `routes.rs`'s
//!   gatekeeper -- so a token that leaks through a picture's address can
//!   show that picture and nothing more.
//!
//! The cookie is not kept: the map is keyed by a hash of it, as
//! `devices.json` is. The media token is kept, so a second tab can be given
//! the same one -- see [`Sessions::media_token`].
//!
//! # When a session ends
//!
//! An hour unused, twelve hours after the password, when the browser signs
//! out, and -- all of that person's at once -- when their vault locks or a
//! different vault is opened in its place. A session is also bound to the address it
//! was opened from: a cookie copied to another device is refused there.
//!
//! "When" means at that moment, not at the next lookup: the supervisor calls
//! [`Sessions::sweep`] every minute, so a session that idles out ends its
//! event stream too rather than carrying on telling a page what changed.
//!
//! # Whose session it is
//!
//! On a server holding several people's vaults one [`Sessions`] holds every
//! browser, each tagged with the person whose password it typed. There is
//! still one cookie map, so a lookup costs what it always did and the
//! gatekeeper needs no loop over people; what changes is that "the vault
//! locked" and "another vault opened" end only that person's sessions
//! ([`Sessions::close_user`], [`Sessions::belongs_to`]), and that nobody can
//! crowd the others out ([`PER_USER`]). A personal server passes its one
//! runtime's id everywhere and behaves as it always did.

use crate::auth::{constant_time_eq, hash, random_token};
use jatayu_core::id::UserId;
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Unused for this long, a session has to type the password again.
pub const IDLE: Duration = Duration::from_secs(60 * 60);
/// However busy, a session lasts this long after the password.
pub const MAX_AGE: Duration = Duration::from_secs(12 * 60 * 60);
/// More open sessions than this and the oldest is ended. A person has a few
/// devices; a hundred sessions is something going wrong.
const MAX_SESSIONS: usize = 32;
/// On a server holding several people, the most one of them may hold, so that
/// somebody signing in from a dozen browsers -- or a script guessing at their
/// own password's worth of sessions -- cannot push the others' out. Under
/// [`MAX_SESSIONS`], which still bounds the lot.
pub const PER_USER: usize = 16;
/// The global ceiling on a server holding several people. [`MAX_SESSIONS`] is
/// one person's worth of devices; shared by everyone it would have a 33rd
/// person's sign-in end somebody else's. [`PER_USER`] bounds each person, so
/// this only bounds the head count times that, and when it is reached the
/// heaviest holder pays.
const MAX_SHARED_SESSIONS: usize = 4096;

/// What every browser session's id starts with. A paired device's id is a
/// bare UUID, so this is what tells a browser from a device in the one place
/// a request carries only a caller's id.
pub const ID_PREFIX: &str = "web-";

/// Is `id` a browser session's id (as a caller's id, with or without the
/// tab the page named after it) and not a paired device's?
pub fn is_session_id(id: &str) -> bool {
    id.starts_with(ID_PREFIX)
}

/// The cookie's name. The `__Host-` prefix makes the browser refuse it
/// unless it is `Secure`, `Path=/` and has no `Domain`, so nothing on
/// another subdomain of the tailnet can set or shadow it.
pub const COOKIE: &str = "__Host-jatayu";

/// What a request learns about the session it belongs to.
#[derive(Debug, Clone)]
pub struct SessionInfo {
    /// The origin its writes are stamped with, and the caller id it acts as:
    /// `web-` and a UUID.
    pub id: String,
    pub proved_at: jiff::Timestamp,
    /// Whose password it was. What the routes behind the gatekeeper resolve
    /// to a person's own service.
    pub user: UserId,
}

/// What a new session hands back, once.
pub struct Opened {
    pub id: String,
    pub cookie: String,
    pub media: String,
}

struct Session {
    id: String,
    user: UserId,
    /// Kept, unlike the cookie, so a second tab or a reload is handed the
    /// same token rather than a fresh one that would break the first tab's
    /// pictures. It is in this process's memory beside the vault's own key.
    media: String,
    peer: IpAddr,
    opened: Instant,
    last_used: Instant,
    proved_at: jiff::Timestamp,
    /// Told when this session ends, so its event stream ends with it.
    ended: tokio::sync::watch::Sender<bool>,
}

impl Session {
    fn live(&self, now: Instant) -> bool {
        now.duration_since(self.last_used) < IDLE && now.duration_since(self.opened) < MAX_AGE
    }

    fn end(&self) {
        let _ = self.ended.send(true);
    }

    fn info(&self) -> SessionInfo {
        SessionInfo { id: self.id.clone(), proved_at: self.proved_at, user: self.user }
    }
}

pub struct Sessions {
    /// Keyed by a hash of the cookie.
    by_cookie: Mutex<HashMap<String, Session>>,
    /// The vault each person's open sessions typed the password of. Opening
    /// another vault in the same process -- the desktop's "open" or "create"
    /// -- must not hand a browser that proved one password the contents of a
    /// vault behind a different one, or behind none.
    vaults: Mutex<HashMap<UserId, PathBuf>>,
    /// The most sessions one person may hold. [`MAX_SESSIONS`] -- no limit of
    /// its own -- on a personal server, [`PER_USER`] on a shared one.
    per_user: usize,
    /// The most sessions the whole server holds: [`MAX_SESSIONS`] for one
    /// person, [`MAX_SHARED_SESSIONS`] for many.
    max_total: usize,
}

impl Default for Sessions {
    fn default() -> Self {
        Self::new()
    }
}

impl Sessions {
    /// The sessions of a personal server: one person, so the global limit is
    /// theirs.
    pub fn new() -> Self {
        Self {
            by_cookie: Mutex::default(),
            vaults: Mutex::default(),
            per_user: MAX_SESSIONS,
            max_total: MAX_SESSIONS,
        }
    }

    /// The sessions of a server holding several people: each held to
    /// [`PER_USER`].
    pub fn for_users() -> Self {
        Self { per_user: PER_USER, max_total: MAX_SHARED_SESSIONS, ..Self::new() }
    }

    /// A session for `user`, who just proved the password of the vault at
    /// `vault` from `peer`.
    pub fn open(&self, user: &UserId, peer: IpAddr, vault: &Path) -> Opened {
        self.belongs_to(user, vault);
        self.vaults.lock().unwrap().insert(*user, vault.to_path_buf());
        let cookie = random_token();
        let media = random_token();
        let id = format!("{ID_PREFIX}{}", uuid::Uuid::now_v7());
        let now = Instant::now();
        let mut map = self.by_cookie.lock().unwrap();
        map.retain(|_, s| {
            let keep = s.live(now);
            if !keep {
                s.end();
            }
            keep
        });
        // This person's own limit first, so that crowding is paid for by the
        // one who crowded; then the global one.
        while map.values().filter(|s| s.user == *user).count() >= self.per_user {
            let oldest = map
                .iter()
                .filter(|(_, s)| s.user == *user)
                .min_by_key(|(_, s)| s.opened)
                .map(|(k, _)| k.clone());
            match oldest.and_then(|k| map.remove(&k)) {
                Some(s) => s.end(),
                None => break,
            }
        }
        while map.len() >= self.max_total {
            let victim = if self.per_user == MAX_SESSIONS {
                // A personal server: one person, so the oldest is theirs.
                map.iter().min_by_key(|(_, s)| s.opened).map(|(k, _)| k.clone())
            } else {
                Self::heaviest_holders_oldest(&map, user)
            };
            match victim.and_then(|k| map.remove(&k)) {
                Some(s) => s.end(),
                None => break,
            }
        }
        map.insert(
            hash(&cookie),
            Session {
                id: id.clone(),
                user: *user,
                media: media.clone(),
                peer,
                opened: now,
                last_used: now,
                proved_at: jiff::Timestamp::now(),
                ended: tokio::sync::watch::channel(false).0,
            },
        );
        Opened { id, cookie, media }
    }

    /// Whose session to end to make room on a shared server: the oldest of
    /// whoever holds the most, so that crowding is paid for by the one who
    /// crowded and never by somebody holding fewer. On a tie, the person
    /// opening this session goes first (their own crowding), then whoever
    /// holds the oldest session.
    fn heaviest_holders_oldest(map: &HashMap<String, Session>, opening: &UserId) -> Option<String> {
        let mut held: HashMap<UserId, (usize, Instant, &String)> = HashMap::new();
        for (key, s) in map {
            let entry = held.entry(s.user).or_insert((0, s.opened, key));
            entry.0 += 1;
            if s.opened < entry.1 {
                entry.1 = s.opened;
                entry.2 = key;
            }
        }
        let most = held.values().map(|(n, _, _)| *n).max()?;
        let mut best: Option<(bool, Instant, &String)> = None;
        for (person, (n, oldest, key)) in &held {
            if *n != most {
                continue;
            }
            // `false` sorts first: the opener is preferred.
            let candidate = (*person != *opening, *oldest, *key);
            if best.as_ref().is_none_or(|b| (candidate.0, candidate.1) < (b.0, b.1)) {
                best = Some(candidate);
            }
        }
        best.map(|(_, _, key)| key.clone())
    }

    /// The session a cookie belongs to, if it is still good and came from
    /// the address it was opened from. Counts as use.
    pub fn by_cookie(&self, cookie: &str, peer: IpAddr) -> Option<SessionInfo> {
        let now = Instant::now();
        let key = hash(cookie);
        let mut map = self.by_cookie.lock().unwrap();
        let live = map.get(&key).is_some_and(|s| s.live(now));
        if !live {
            if let Some(s) = map.remove(&key) {
                s.end();
            }
            return None;
        }
        let session = map.get_mut(&key)?;
        if session.peer != peer {
            return None;
        }
        session.last_used = now;
        Some(session.info())
    }

    /// The media token handed out with a session, for a page to rebuild its
    /// addresses after a reload. Only ever answered to a request that carried
    /// that session's cookie.
    pub fn media_token(&self, cookie: &str, peer: IpAddr) -> Option<String> {
        let map = self.by_cookie.lock().unwrap();
        map.get(&hash(cookie))
            .filter(|s| s.peer == peer && s.live(Instant::now()))
            .map(|s| s.media.clone())
    }

    /// The session a media token belongs to. Does not count as use: a page
    /// left open draws pictures without anybody being there.
    pub fn by_media(&self, token: &str, peer: IpAddr) -> Option<SessionInfo> {
        let now = Instant::now();
        let map = self.by_cookie.lock().unwrap();
        map.values()
            .find(|s| constant_time_eq(&s.media, token))
            .filter(|s| s.peer == peer && s.live(now))
            .map(Session::info)
    }

    /// The session with this id, if it is still good. For a route behind the
    /// gatekeeper, which already matched the cookie or the token to it.
    pub fn by_id(&self, id: &str) -> Option<SessionInfo> {
        let now = Instant::now();
        let map = self.by_cookie.lock().unwrap();
        map.values().find(|s| s.id == id && s.live(now)).map(Session::info)
    }

    /// Count a long-lived connection of session `id` -- a voice session --
    /// as use, as each request is. Whether the session is still good.
    pub fn keep_alive(&self, id: &str) -> bool {
        let now = Instant::now();
        let mut map = self.by_cookie.lock().unwrap();
        match map.values_mut().find(|s| s.id == id && s.live(now)) {
            Some(session) => {
                session.last_used = now;
                true
            }
            None => false,
        }
    }

    /// Something that resolves when the session `id` ends -- or at once, if
    /// it already has.
    pub fn ended(&self, id: &str) -> tokio::sync::watch::Receiver<bool> {
        let map = self.by_cookie.lock().unwrap();
        match map.values().find(|s| s.id == id) {
            Some(s) => s.ended.subscribe(),
            None => tokio::sync::watch::channel(true).1,
        }
    }

    /// Sign one browser out.
    pub fn close(&self, cookie: &str) {
        if let Some(s) = self.by_cookie.lock().unwrap().remove(&hash(cookie)) {
            s.end();
        }
    }

    /// Are `user`'s open sessions for the vault at `vault`? If they were
    /// opened on another one, all of that person's are ended here and the
    /// answer is no. Nobody else's are touched.
    pub fn belongs_to(&self, user: &UserId, vault: &Path) -> bool {
        let mut vaults = self.vaults.lock().unwrap();
        match vaults.get(user) {
            Some(theirs) if theirs != vault => {
                vaults.remove(user);
                drop(vaults);
                self.close_user(user);
                false
            }
            _ => true,
        }
    }

    /// End every session that has idled out or grown too old, and with it
    /// the event stream it may still have open.
    pub fn sweep(&self) {
        let now = Instant::now();
        self.by_cookie.lock().unwrap().retain(|_, s| {
            let keep = s.live(now);
            if !keep {
                s.end();
            }
            keep
        });
    }

    /// Sign every browser out. What shutting the server down does.
    pub fn close_all(&self) {
        let mut map = self.by_cookie.lock().unwrap();
        for (_, s) in map.drain() {
            s.end();
        }
    }

    /// Sign `user`'s browsers out, and nobody else's. What their vault
    /// locking, or their being switched off, does.
    pub fn close_user(&self, user: &UserId) {
        self.by_cookie.lock().unwrap().retain(|_, s| {
            let keep = s.user != *user;
            if !keep {
                s.end();
            }
            keep
        });
    }

    /// How many of `user`'s are open right now.
    pub fn count_user(&self, user: &UserId) -> usize {
        let now = Instant::now();
        self.by_cookie.lock().unwrap().values().filter(|s| s.user == *user && s.live(now)).count()
    }

    /// How many are open right now, for the settings pane.
    pub fn count(&self) -> usize {
        let now = Instant::now();
        self.by_cookie.lock().unwrap().values().filter(|s| s.live(now)).count()
    }
}

/// The value of the session cookie in a request's `Cookie` header, if any.
pub fn cookie_from(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, value)| value.to_string())
}

/// The `Set-Cookie` that starts a session, and the one that ends it.
pub fn set_cookie(value: &str) -> String {
    format!(
        "{COOKIE}={value}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={}",
        MAX_AGE.as_secs()
    )
}

pub fn clear_cookie() -> String {
    format!("{COOKIE}=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() -> IpAddr {
        "100.64.0.5".parse().unwrap()
    }

    fn elsewhere() -> IpAddr {
        "100.96.163.56".parse().unwrap()
    }

    fn vault() -> &'static Path {
        Path::new("/vaults/journal")
    }

    fn me() -> UserId {
        UserId(uuid::Uuid::from_u128(1))
    }

    fn you() -> UserId {
        UserId(uuid::Uuid::from_u128(2))
    }

    #[test]
    fn opening_another_vault_ends_every_session_on_the_first() {
        let sessions = Sessions::new();
        let opened = sessions.open(&me(), here(), vault());
        let ended = sessions.ended(&opened.id);
        assert!(sessions.belongs_to(&me(), vault()));
        assert!(!sessions.belongs_to(&me(), Path::new("/vaults/other")));
        assert!(*ended.borrow());
        assert!(sessions.by_cookie(&opened.cookie, here()).is_none());
        // And a session opened on the new one is its own.
        let fresh = sessions.open(&me(), here(), Path::new("/vaults/other"));
        assert!(sessions.belongs_to(&me(), Path::new("/vaults/other")));
        assert!(sessions.by_cookie(&fresh.cookie, here()).is_some());
    }

    #[test]
    fn a_sweep_ends_a_session_that_idled_out_and_tells_its_stream() {
        let sessions = Sessions::new();
        let stale = sessions.open(&me(), here(), vault());
        let fresh = sessions.open(&me(), here(), vault());
        let ended = sessions.ended(&stale.id);
        for s in sessions.by_cookie.lock().unwrap().values_mut() {
            if s.id == stale.id {
                s.last_used = Instant::now() - IDLE - Duration::from_secs(1);
            }
        }
        sessions.sweep();
        assert!(*ended.borrow(), "the idle session's stream was told");
        assert!(!*sessions.ended(&fresh.id).borrow());
        assert_eq!(sessions.count(), 1);
    }

    #[test]
    fn a_cookie_finds_its_session_from_where_it_was_opened_and_nowhere_else() {
        let sessions = Sessions::new();
        let opened = sessions.open(&me(), here(), vault());
        let found = sessions.by_cookie(&opened.cookie, here()).unwrap();
        assert_eq!(found.id, opened.id);
        assert!(found.id.starts_with("web-"));
        assert!(sessions.by_cookie(&opened.cookie, elsewhere()).is_none());
        assert!(sessions.by_cookie("not-a-cookie", here()).is_none());
    }

    #[test]
    fn a_media_token_finds_its_session_but_is_not_the_cookie() {
        let sessions = Sessions::new();
        let opened = sessions.open(&me(), here(), vault());
        assert_eq!(sessions.by_media(&opened.media, here()).unwrap().id, opened.id);
        assert!(sessions.by_media(&opened.media, elsewhere()).is_none());
        // The two secrets are not interchangeable.
        assert!(sessions.by_cookie(&opened.media, here()).is_none());
        assert!(sessions.by_media(&opened.cookie, here()).is_none());
    }

    #[test]
    fn a_reload_is_handed_the_same_media_token_but_only_with_the_cookie() {
        let sessions = Sessions::new();
        let opened = sessions.open(&me(), here(), vault());
        assert_eq!(sessions.media_token(&opened.cookie, here()).as_deref(), Some(&*opened.media));
        assert!(sessions.media_token(&opened.cookie, elsewhere()).is_none());
        assert!(sessions.media_token(&opened.media, here()).is_none());
    }

    #[test]
    fn closing_everything_ends_every_session_and_tells_its_stream() {
        let sessions = Sessions::new();
        let a = sessions.open(&me(), here(), vault());
        let b = sessions.open(&me(), elsewhere(), vault());
        let ended = sessions.ended(&a.id);
        assert!(!*ended.borrow());
        sessions.close_all();
        assert!(*ended.borrow());
        assert!(sessions.by_cookie(&a.cookie, here()).is_none());
        assert!(sessions.by_cookie(&b.cookie, elsewhere()).is_none());
        assert_eq!(sessions.count(), 0);
        // A session that is already gone reads as ended straight away.
        assert!(*sessions.ended(&a.id).borrow());
    }

    #[test]
    fn a_browsers_id_is_told_from_a_devices() {
        let sessions = Sessions::for_users();
        let opened = sessions.open(&me(), here(), vault());
        assert!(is_session_id(&opened.id));
        assert!(is_session_id(&format!("{}.tab1", opened.id)));
        assert!(!is_session_id(&uuid::Uuid::now_v7().to_string()));
    }

    #[test]
    fn signing_out_ends_one_session() {
        let sessions = Sessions::new();
        let a = sessions.open(&me(), here(), vault());
        let b = sessions.open(&me(), here(), vault());
        sessions.close(&a.cookie);
        assert!(sessions.by_cookie(&a.cookie, here()).is_none());
        assert!(sessions.by_cookie(&b.cookie, here()).is_some());
    }

    #[test]
    fn too_many_sessions_ends_the_oldest() {
        let sessions = Sessions::new();
        let first = sessions.open(&me(), here(), vault());
        for _ in 0..MAX_SESSIONS {
            sessions.open(&me(), here(), vault());
        }
        assert!(sessions.by_cookie(&first.cookie, here()).is_none());
        assert_eq!(sessions.count(), MAX_SESSIONS);
    }

    #[test]
    fn a_session_says_whose_it_is_whichever_way_it_is_found() {
        let sessions = Sessions::for_users();
        let mine = sessions.open(&me(), here(), vault());
        let yours = sessions.open(&you(), here(), Path::new("/vaults/other"));
        assert_eq!(sessions.by_cookie(&mine.cookie, here()).unwrap().user, me());
        assert_eq!(sessions.by_media(&yours.media, here()).unwrap().user, you());
        assert_eq!(sessions.by_id(&yours.id).unwrap().user, you());
    }

    #[test]
    fn locking_one_person_ends_only_their_sessions() {
        let sessions = Sessions::for_users();
        let mine = sessions.open(&me(), here(), vault());
        let yours = sessions.open(&you(), here(), Path::new("/vaults/other"));
        let ended = sessions.ended(&mine.id);
        let theirs = sessions.ended(&yours.id);
        sessions.close_user(&me());
        assert!(*ended.borrow());
        assert!(!*theirs.borrow(), "somebody else's browser was not signed out");
        assert!(sessions.by_cookie(&mine.cookie, here()).is_none());
        assert!(sessions.by_cookie(&yours.cookie, here()).is_some());
        assert_eq!(sessions.count_user(&me()), 0);
        assert_eq!(sessions.count_user(&you()), 1);
    }

    #[test]
    fn another_vault_under_one_person_does_not_end_anybody_elses() {
        let sessions = Sessions::for_users();
        let mine = sessions.open(&me(), here(), vault());
        let yours = sessions.open(&you(), here(), Path::new("/vaults/other"));
        assert!(!sessions.belongs_to(&me(), Path::new("/vaults/replaced")));
        assert!(sessions.by_cookie(&mine.cookie, here()).is_none());
        assert!(sessions.by_cookie(&yours.cookie, here()).is_some());
        // Each person's vault is their own: the same path as another's is
        // not a reason to end anything.
        assert!(sessions.belongs_to(&you(), Path::new("/vaults/other")));
    }

    #[test]
    fn one_person_cannot_crowd_the_others_out() {
        let sessions = Sessions::for_users();
        let yours = sessions.open(&you(), here(), vault());
        let first = sessions.open(&me(), here(), vault());
        for _ in 0..PER_USER {
            sessions.open(&me(), here(), vault());
        }
        assert!(sessions.by_cookie(&first.cookie, here()).is_none(), "their oldest went");
        assert_eq!(sessions.count_user(&me()), PER_USER);
        assert!(sessions.by_cookie(&yours.cookie, here()).is_some(), "yours stayed");
    }

    #[test]
    fn the_global_limit_still_holds_across_people() {
        // At the personal ceiling, to see the bound work without opening
        // thousands; a shared server's own is `MAX_SHARED_SESSIONS`.
        let sessions = Sessions { max_total: MAX_SESSIONS, ..Sessions::for_users() };
        for i in 0..(MAX_SESSIONS * 2) {
            // Spread over enough people that none reaches its own limit.
            let who = UserId(uuid::Uuid::from_u128(100 + (i as u128 % 8)));
            sessions.open(&who, here(), vault());
        }
        assert_eq!(sessions.count(), MAX_SESSIONS);
    }

    #[test]
    fn at_the_global_limit_the_person_holding_the_most_pays_never_somebody_with_fewer() {
        let sessions = Sessions { max_total: MAX_SESSIONS, ..Sessions::for_users() };
        // You hold the oldest session; I hold the most; another fills the cap.
        let yours = sessions.open(&you(), here(), vault());
        let other = UserId(uuid::Uuid::from_u128(4));
        for _ in 0..(MAX_SESSIONS - 1 - PER_USER) {
            sessions.open(&other, here(), vault());
        }
        for _ in 0..PER_USER {
            sessions.open(&me(), here(), vault());
        }
        assert_eq!(sessions.count(), MAX_SESSIONS);
        // A third person arriving ends one of mine, not the oldest overall.
        let third = UserId(uuid::Uuid::from_u128(3));
        let theirs = sessions.open(&third, here(), vault());
        assert!(sessions.by_cookie(&yours.cookie, here()).is_some(), "yours stayed");
        assert!(sessions.by_cookie(&theirs.cookie, here()).is_some());
        assert_eq!(sessions.count_user(&me()), PER_USER - 1);
        assert_eq!(sessions.count(), MAX_SESSIONS);
    }

    #[test]
    fn a_shared_server_does_not_end_one_persons_session_for_anothers_at_thirty_two() {
        let sessions = Sessions::for_users();
        let first = sessions.open(&UserId(uuid::Uuid::from_u128(1000)), here(), vault());
        for n in 0..(MAX_SESSIONS as u128 + 8) {
            sessions.open(&UserId(uuid::Uuid::from_u128(2000 + n)), here(), vault());
        }
        assert!(sessions.by_cookie(&first.cookie, here()).is_some());
        assert_eq!(sessions.count(), MAX_SESSIONS + 9);
    }

    #[test]
    fn the_cookie_is_read_out_of_a_header_with_others_in_it() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            format!("theme=dark; {COOKIE}=abc123; other=1").parse().unwrap(),
        );
        assert_eq!(cookie_from(&headers).as_deref(), Some("abc123"));
        assert!(set_cookie("x").contains("HttpOnly"));
        assert!(set_cookie("x").contains("SameSite=Strict"));
        assert!(clear_cookie().contains("Max-Age=0"));
    }
}
