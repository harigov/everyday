//! Notifications on the person's phone from the web app on its home screen:
//! Web Push.
//!
//! A phone (or any browser) that has the web app open over the tailnet can
//! ask for notifications: its browser makes a key pair and a secret, and
//! asks its push service -- Apple's for an iPhone, Google's for Android
//! Chrome -- for an address that reaches it. The page hands those to
//! [`Service::add_phone`], which keeps them, sealed, beside this vault's own
//! signing key ([`crypto::Vapid`]) in one secret
//! (`Vault::push_secret`). To notify the phone, the service seals the
//! message for that browser alone ([`crypto::encrypt`]), signs a token
//! saying it is this vault sending, and posts both to that address. The
//! push service wakes the phone and the web app's service worker
//! (`ui/public/sw.js`) opens the message and shows it.
//!
//! # Decided here
//!
//! - **Outbound only.** The web app itself stays reachable only on the
//!   tailnet; this module only ever *sends*, to a push service on the open
//!   internet ([`crate::http::public_client`]), and only to an address on a
//!   known push service's host ([`endpoint_audience`]) -- a subscription
//!   that named anything else would be a way to make this machine post to
//!   an address of somebody's choosing.
//! - **What the push service sees** is that this server sent that phone a
//!   push, when, and about how big. The words are sealed for the phone; and
//!   what goes on a lock screen follows the notices' rule (no private words:
//!   `notices::channels::may_show_words`).
//! - **The contact** a push service may write to about misuse is the
//!   project's address ([`SUBJECT`]), never the person's.
//! - **No Apple or Google account.** The signing key is made here, the first
//!   time a phone asks for it.
//! - **A phone that is gone** -- the app removed, notifications turned off
//!   -- is answered "gone" (404 or 410) by its push service, and forgotten.
//!
//! Calls ride on the same pushes: see [`calls`].

pub(crate) mod calls;
pub(crate) mod crypto;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use jatayu_core::{ConversationId, Vault};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::error::{CommandError, CommandResult, codes};
use crate::service::{Service, blocking};
use crypto::Vapid;

pub(crate) use calls::Calls;
pub use calls::RingAction;

/// Who a push service may contact about these pushes: the project, which is
/// what every server running it has in common, and nothing of the person's.
pub(crate) const SUBJECT: &str = "https://github.com/harigov/jatayu";

/// The most phones and browsers one vault keeps for pushes. More than a
/// person has; a page that subscribes in a loop does not grow the list
/// without end.
pub(crate) const MAX_PHONES: usize = 20;

/// The longest a phone's name may be, in characters.
const MAX_LABEL_CHARS: usize = 60;

/// Pushes refused in a row (not "gone") after which a phone no longer
/// counts as a way to reach the person: the router goes to the chat
/// instead, while pushes are still tried.
const UNREACHABLE_AFTER: u32 = 3;

/// How long one push service may take to take a push.
const SEND_TIMEOUT: Duration = Duration::from_secs(15);

/// The most a push's text may be, in bytes: push services take 4 KB of
/// sealed payload, and the sealing adds 103 bytes.
const MAX_PAYLOAD_BYTES: usize = 3_000;

/// The longest a notification's body may be, in characters.
const MAX_BODY_CHARS: usize = 500;

/// Push services a phone's push address may be on. Apple's for Safari on an
/// iPhone, an iPad or a Mac; Google's for Chrome, Android's browsers and
/// Edge on Android; Mozilla's for Firefox; Microsoft's for Edge on Windows.
const PUSH_SERVICES: &[&str] = &[
    "fcm.googleapis.com",
    "android.googleapis.com",
    ".push.apple.com",
    ".push.services.mozilla.com",
    ".notify.windows.com",
];

/// What the vault keeps: the signing key and the phones.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    /// The VAPID key, as a PKCS#8 document in base64url.
    key: String,
    #[serde(default)]
    phones: Vec<Phone>,
}

/// One phone or browser that asked for notifications.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Phone {
    id: String,
    /// Where its push service takes pushes for it.
    endpoint: String,
    /// Its browser's P-256 key, base64url.
    p256dh: String,
    /// Its browser's authentication secret, base64url.
    auth: String,
    label: String,
    added: Timestamp,
    #[serde(default)]
    last_ok: Option<Timestamp>,
    /// Pushes refused in a row (not "gone": those forget it at once).
    #[serde(default)]
    failures: u32,
}

/// A phone, as Settings shows it: never its address or keys.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PushPhone {
    pub id: String,
    pub label: String,
    pub added: Timestamp,
    pub last_ok: Option<Timestamp>,
}

impl From<&Phone> for PushPhone {
    fn from(p: &Phone) -> Self {
        Self { id: p.id.clone(), label: p.label.clone(), added: p.added, last_ok: p.last_ok }
    }
}

/// What a push says, as the service worker reads it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Payload {
    pub kind: PayloadKind,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// A newer notification with the same tag replaces the older one on the
    /// phone: a notice's key, or a call's id.
    pub tag: String,
    /// Where the app opens when the notification is tapped.
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// A ringing call's secret, for the service worker's "Decline" and for
    /// the page opening on it while its person signs in -- see
    /// [`calls`]. Only ever inside the sealed push.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<ConversationId>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PayloadKind {
    Notice,
    Call,
    MissedCall,
    Test,
}

/// How hard the push service should try to wake the phone now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Urgency {
    Normal,
    High,
}

impl Urgency {
    fn header(self) -> &'static str {
        match self {
            Urgency::Normal => "normal",
            Urgency::High => "high",
        }
    }
}

/// How a push to one phone went.
#[derive(Debug)]
enum Sent {
    Ok,
    /// Its push service no longer knows it: forget it.
    Gone,
    Failed(String),
}

/// The service's side of pushes: one writer at a time to the stored list,
/// and the count of phones, kept so the router need not unseal the list on
/// every pass.
#[derive(Default)]
pub(crate) struct Phones {
    write: Mutex<()>,
    /// `(the vault it was counted for, by address; how many phones reach
    /// the person)`.
    count: Mutex<Option<(usize, usize)>>,
    /// When the app was last touched on a phone or in a browser: a paired
    /// device's or the web app's `touch`. The router does not push to a phone
    /// whose person is using the app on it.
    touched: Mutex<Option<Timestamp>>,
    pub(crate) calls: Calls,
}

impl Phones {
    fn remember(&self, vault: &Arc<Vault>, phones: &[Phone]) {
        let reachable = phones.iter().filter(|p| p.failures < UNREACHABLE_AFTER).count();
        *self.count.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((Arc::as_ptr(vault) as usize, reachable));
    }

    /// The app was used on a phone or in a browser just now.
    pub(crate) fn touched_at(&self, at: Timestamp) {
        *self.touched.lock().unwrap_or_else(|e| e.into_inner()) = Some(at);
    }

    /// When the app was last used on a phone or in a browser.
    pub(crate) fn last_touched(&self) -> Option<Timestamp> {
        *self.touched.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The push service's origin, for a phone's push address: the token's
/// audience. Refuses an address that is not https on one of
/// [`PUSH_SERVICES`], or that carries a name, a password or a port.
pub(crate) fn endpoint_audience(endpoint: &str) -> Result<String, String> {
    let refused = || "That is not a push service this app sends to.".to_string();
    let url = reqwest::Url::parse(endpoint).map_err(|_| refused())?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err(refused());
    }
    if url.port().is_some_and(|p| p != 443) {
        return Err(refused());
    }
    let host = url.host_str().ok_or_else(refused)?.to_ascii_lowercase();
    let known = PUSH_SERVICES.iter().any(|service| match service.strip_prefix('.') {
        Some(domain) => host.ends_with(service) && host.len() > domain.len() + 1,
        None => host == *service,
    });
    if !known {
        return Err(refused());
    }
    Ok(format!("https://{host}"))
}

fn read(vault: &Vault) -> CommandResult<Option<Stored>> {
    let Some(bytes) = vault.push_secret()? else { return Ok(None) };
    serde_json::from_slice(&bytes).map(Some).map_err(|e| {
        CommandError::new(codes::INTERNAL, format!("the push settings could not be read: {e}"))
    })
}

fn write(vault: &Vault, stored: &Stored) -> CommandResult<()> {
    let bytes = serde_json::to_vec(stored)
        .map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))?;
    vault.save_push_secret(&bytes)?;
    Ok(())
}

/// The stored state with a key, made now if there was none.
fn with_key(vault: &Vault) -> CommandResult<Stored> {
    if let Some(stored) = read(vault)? {
        return Ok(stored);
    }
    let pkcs8 = Vapid::generate().map_err(|e| CommandError::new(codes::INTERNAL, e))?;
    let stored = Stored { key: crypto::encode_b64(&pkcs8), phones: Vec::new() };
    write(vault, &stored)?;
    Ok(stored)
}

fn vapid(stored: &Stored) -> Result<Vapid, String> {
    let pkcs8 = crypto::decode_b64(&stored.key)
        .ok_or_else(|| "the key for push notifications could not be read".to_string())?;
    Vapid::from_pkcs8(&pkcs8)
}

/// `text` cut to at most `max` characters, on a character boundary, with
/// an ellipsis when anything was cut.
pub(crate) fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The push's text, kept under what a push service takes: the body is cut
/// shorter until it fits.
fn encode(payload: &Payload) -> Result<Vec<u8>, String> {
    let mut payload = payload.clone();
    payload.body = payload.body.map(|b| clip(&b, MAX_BODY_CHARS));
    payload.title = clip(&payload.title, 120);
    loop {
        let bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
        if bytes.len() <= MAX_PAYLOAD_BYTES {
            return Ok(bytes);
        }
        match payload.body.as_deref() {
            Some(body) if body.chars().count() > 20 => {
                let shorter = body.chars().count() / 2;
                payload.body = Some(clip(body, shorter));
            }
            _ => {
                payload.body = None;
                let bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
                return if bytes.len() <= MAX_PAYLOAD_BYTES {
                    Ok(bytes)
                } else {
                    Err("the notification is too long to send".into())
                };
            }
        }
    }
}

/// Post one sealed push to one phone.
async fn send_one(
    vapid: &Vapid,
    phone: &Phone,
    text: &[u8],
    ttl: u32,
    urgency: Urgency,
    topic: Option<&str>,
    now: Timestamp,
) -> Sent {
    let audience = match endpoint_audience(&phone.endpoint) {
        Ok(audience) => audience,
        // Kept from before a rule changed: never sent to.
        Err(_) => return Sent::Gone,
    };
    let (Some(ua_public), Some(auth)) =
        (crypto::decode_b64(&phone.p256dh), crypto::decode_b64(&phone.auth))
    else {
        return Sent::Gone;
    };
    let body = match crypto::encrypt(&ua_public, &auth, text) {
        Ok(body) => body,
        Err(why) => return Sent::Failed(why),
    };
    let authorization = match vapid.authorization(&audience, SUBJECT, now) {
        Ok(a) => a,
        Err(why) => return Sent::Failed(why),
    };
    let client = match crate::http::public_client() {
        Ok(client) => client,
        Err(e) => return Sent::Failed(e.message),
    };
    let mut request = client
        .post(&phone.endpoint)
        .timeout(SEND_TIMEOUT)
        .header("TTL", ttl.to_string())
        .header("Urgency", urgency.header())
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("Authorization", authorization)
        .body(body);
    if let Some(topic) = topic {
        request = request.header("Topic", topic);
    }
    match request.send().await {
        Ok(response) => match response.status().as_u16() {
            200..=299 => Sent::Ok,
            404 | 410 => Sent::Gone,
            status => {
                let reason = response.text().await.unwrap_or_default();
                Sent::Failed(format!("its push service answered {status}: {}", clip(&reason, 200)))
            }
        },
        Err(e) => Sent::Failed(format!("its push service could not be reached: {e}")),
    }
}

/// Settings' name for a phone, from what the page says it is.
fn label_of(label: &str) -> String {
    let label: String = label.chars().filter(|c| !c.is_control()).collect();
    let label = clip(&label, MAX_LABEL_CHARS);
    if label.is_empty() { "A phone or browser".to_string() } else { label }
}

impl Service {
    /// How many phones the person can be reached on by a push: those whose
    /// pushes are not being refused ([`UNREACHABLE_AFTER`]). Reads the vault
    /// the first time for each vault, then answers from memory: run it on a
    /// blocking thread ([`blocking`]). A read that fails -- the vault locking
    /// in the middle -- is answered 0 and not remembered.
    pub(crate) fn phone_count(&self, vault: &Arc<Vault>) -> usize {
        let here = Arc::as_ptr(vault) as usize;
        if let Some((counted, n)) = *self.phones.count.lock().unwrap_or_else(|e| e.into_inner())
            && counted == here
        {
            return n;
        }
        match read(vault) {
            Ok(stored) => {
                let phones = stored.map(|s| s.phones).unwrap_or_default();
                self.phones.remember(vault, &phones);
                phones.iter().filter(|p| p.failures < UNREACHABLE_AFTER).count()
            }
            Err(e) => {
                tracing::debug!(error = %e.message, "the push settings could not be read");
                0
            }
        }
    }

    /// Whether any phone gets this vault's pushes, read on a blocking
    /// thread.
    pub(crate) async fn has_phone(self: &Arc<Self>) -> bool {
        let Some(vault) = self.get().filter(|v| v.is_unlocked()) else { return false };
        let service = self.clone();
        blocking(move || Ok(service.phone_count(&vault))).await.is_ok_and(|n| n > 0)
    }

    fn open_vault(&self) -> CommandResult<Arc<Vault>> {
        self.get()
            .filter(|v| v.is_unlocked())
            .ok_or_else(|| CommandError::new(codes::LOCKED, "the vault is locked"))
    }

    /// The public key a browser subscribes with, made the first time it is
    /// asked for.
    pub async fn push_public_key(self: &Arc<Self>) -> CommandResult<String> {
        let vault = self.open_vault()?;
        let service = self.clone();
        blocking(move || {
            let _writing = service.phones.write.lock().unwrap_or_else(|e| e.into_inner());
            let stored = with_key(&vault)?;
            vapid(&stored)
                .map(|v| v.public_key())
                .map_err(|e| CommandError::new(codes::INTERNAL, e))
        })
        .await
    }

    /// Keep a browser's subscription. The same address again (the page
    /// subscribing once more after an update) replaces its keys and name
    /// rather than adding a second phone.
    pub async fn add_phone(
        self: &Arc<Self>,
        endpoint: String,
        p256dh: String,
        auth: String,
        label: String,
    ) -> CommandResult<PushPhone> {
        endpoint_audience(&endpoint).map_err(|why| CommandError::new(codes::INVALID, why))?;
        let key = crypto::decode_b64(&p256dh).filter(|k| k.len() == 65 && k[0] == 4);
        let secret = crypto::decode_b64(&auth).filter(|a| a.len() == 16);
        if key.is_none() || secret.is_none() {
            return Err(CommandError::new(
                codes::INVALID,
                "That browser's notification keys could not be read.",
            ));
        }
        let vault = self.open_vault()?;
        let (service, now) = (self.clone(), self.now());
        blocking(move || {
            let _writing = service.phones.write.lock().unwrap_or_else(|e| e.into_inner());
            let mut stored = with_key(&vault)?;
            let label = label_of(&label);
            let phone = match stored.phones.iter_mut().find(|p| p.endpoint == endpoint) {
                Some(phone) => {
                    phone.p256dh = p256dh;
                    phone.auth = auth;
                    phone.label = label;
                    phone.failures = 0;
                    phone.clone()
                }
                None => {
                    if stored.phones.len() >= MAX_PHONES {
                        return Err(CommandError::new(
                            codes::INVALID,
                            format!(
                                "{MAX_PHONES} phones and browsers already get notifications. \
                                 Remove one first."
                            ),
                        ));
                    }
                    let phone = Phone {
                        id: uuid::Uuid::new_v4().simple().to_string(),
                        endpoint,
                        p256dh,
                        auth,
                        label,
                        added: now,
                        last_ok: None,
                        failures: 0,
                    };
                    stored.phones.push(phone.clone());
                    phone
                }
            };
            write(&vault, &stored)?;
            service.phones.remember(&vault, &stored.phones);
            Ok(PushPhone::from(&phone))
        })
        .await
    }

    /// Stop pushing to a phone, by its id or by its push address (a page
    /// turning its own notifications off knows only that). Whether there
    /// was one.
    pub async fn remove_phone(
        self: &Arc<Self>,
        id: Option<String>,
        endpoint: Option<String>,
    ) -> CommandResult<bool> {
        let vault = self.open_vault()?;
        let service = self.clone();
        blocking(move || {
            let _writing = service.phones.write.lock().unwrap_or_else(|e| e.into_inner());
            let Some(mut stored) = read(&vault)? else { return Ok(false) };
            let before = stored.phones.len();
            stored.phones.retain(|p| {
                id.as_deref() != Some(p.id.as_str()) && endpoint.as_deref() != Some(&p.endpoint)
            });
            let removed = stored.phones.len() != before;
            if removed {
                write(&vault, &stored)?;
            }
            service.phones.remember(&vault, &stored.phones);
            Ok(removed)
        })
        .await
    }

    /// The phones that get pushes, oldest first. `mine` is the push address
    /// of the browser asking, so Settings can say which one is this.
    pub async fn list_phones(
        self: &Arc<Self>,
        mine: Option<String>,
    ) -> CommandResult<(Vec<PushPhone>, Option<String>)> {
        let vault = self.open_vault()?;
        let service = self.clone();
        blocking(move || {
            let stored = read(&vault)?;
            let phones = stored.map(|s| s.phones).unwrap_or_default();
            service.phones.remember(&vault, &phones);
            let this =
                mine.and_then(|m| phones.iter().find(|p| p.endpoint == m).map(|p| p.id.clone()));
            Ok((phones.iter().map(PushPhone::from).collect(), this))
        })
        .await
    }

    /// Push `payload` to every phone, or to the one with `only`, at once and
    /// side by side. How many took it; `Err` with the reasons when none did
    /// (and `Ok(0)` when there is no phone to push to). A phone its push
    /// service says is gone is forgotten.
    pub(crate) async fn push_to_phones(
        self: &Arc<Self>,
        payload: &Payload,
        ttl: u32,
        urgency: Urgency,
        topic: Option<&str>,
        only: Option<&str>,
    ) -> Result<usize, String> {
        let vault = self.open_vault().map_err(|e| e.message)?;
        let stored = {
            let vault = vault.clone();
            blocking(move || read(&vault)).await.map_err(|e| e.message)?
        };
        let Some(stored) = stored else { return Ok(0) };
        let phones: Vec<Phone> =
            stored.phones.iter().filter(|p| only.is_none_or(|id| p.id == id)).cloned().collect();
        if phones.is_empty() {
            return Ok(0);
        }
        let vapid = vapid(&stored)?;
        let text = encode(payload)?;
        let now = self.now();
        let sent = futures::future::join_all(
            phones.iter().map(|p| send_one(&vapid, p, &text, ttl, urgency, topic, now)),
        )
        .await;

        let mut took = 0;
        let mut reasons = Vec::new();
        let mut outcome: Vec<(String, Sent)> = Vec::new();
        for (phone, sent) in phones.iter().zip(sent) {
            match &sent {
                Sent::Ok => took += 1,
                Sent::Gone => {
                    reasons.push(format!("{} no longer takes notifications", phone.label))
                }
                Sent::Failed(why) => {
                    tracing::info!(phone = %phone.label, %why, "a push was not taken");
                    reasons.push(format!("{}: {why}", phone.label));
                }
            }
            outcome.push((phone.id.clone(), sent));
        }
        let service = self.clone();
        let saved = blocking(move || {
            let _writing = service.phones.write.lock().unwrap_or_else(|e| e.into_inner());
            let Some(mut stored) = read(&vault)? else { return Ok(()) };
            for (id, sent) in &outcome {
                match sent {
                    Sent::Gone => stored.phones.retain(|p| &p.id != id),
                    Sent::Ok => {
                        if let Some(p) = stored.phones.iter_mut().find(|p| &p.id == id) {
                            p.last_ok = Some(now);
                            p.failures = 0;
                        }
                    }
                    Sent::Failed(_) => {
                        if let Some(p) = stored.phones.iter_mut().find(|p| &p.id == id) {
                            p.failures = p.failures.saturating_add(1);
                        }
                    }
                }
            }
            if vault.is_writable() {
                write(&vault, &stored)?;
            }
            service.phones.remember(&vault, &stored.phones);
            Ok(())
        })
        .await;
        if let Err(e) = saved {
            tracing::debug!(error = %e.message, "what came of a push could not be written down");
        }
        if took == 0 { Err(reasons.join("; ")) } else { Ok(took) }
    }

    /// Send one phone (or all of them) a notification saying notifications
    /// work, from Settings.
    pub async fn test_push(self: &Arc<Self>, only: Option<String>) -> CommandResult<usize> {
        let payload = Payload {
            kind: PayloadKind::Test,
            title: "Notifications are on".into(),
            body: Some("This is how Jatayu will reach you on this device.".into()),
            tag: "test".into(),
            url: "/".into(),
            call: None,
            token: None,
            conversation: None,
        };
        match self.push_to_phones(&payload, 300, Urgency::Normal, None, only.as_deref()).await {
            Ok(0) => Err(CommandError::new(
                codes::NOT_FOUND,
                "No phone or browser has notifications turned on.",
            )),
            Ok(n) => Ok(n),
            Err(why) => Err(CommandError::new(codes::NETWORK, why)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_known_push_services_https_address_is_taken() {
        assert_eq!(
            endpoint_audience("https://web.push.apple.com/QAbc123").unwrap(),
            "https://web.push.apple.com"
        );
        assert_eq!(
            endpoint_audience("https://fcm.googleapis.com/fcm/send/abc:def").unwrap(),
            "https://fcm.googleapis.com"
        );
        assert!(endpoint_audience("https://updates.push.services.mozilla.com/wpush/v2/x").is_ok());
        assert!(endpoint_audience("http://fcm.googleapis.com/fcm/send/x").is_err(), "plain http");
        assert!(endpoint_audience("https://evil.example/fcm.googleapis.com").is_err());
        assert!(endpoint_audience("https://fcm.googleapis.com.evil.example/x").is_err());
        assert!(endpoint_audience("https://push.apple.com/x").is_err(), "the bare domain");
        assert!(endpoint_audience("https://notpush.apple.com/x").is_err());
        assert!(endpoint_audience("https://fcm.googleapis.com:8443/x").is_err(), "another port");
        assert!(endpoint_audience("https://me:pw@fcm.googleapis.com/x").is_err());
        assert!(endpoint_audience("https://192.168.1.1/x").is_err());
        assert!(endpoint_audience("not a url").is_err());
    }

    #[test]
    fn a_long_notification_is_cut_to_fit_a_push() {
        let payload = Payload {
            kind: PayloadKind::Notice,
            title: "t".repeat(400),
            body: Some("é".repeat(5_000)),
            tag: "k".into(),
            url: "/".into(),
            call: None,
            token: None,
            conversation: None,
        };
        let bytes = encode(&payload).unwrap();
        assert!(bytes.len() <= MAX_PAYLOAD_BYTES);
        let back: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(back["body"].as_str().unwrap().ends_with('…'));
        assert_eq!(back["title"].as_str().unwrap().chars().count(), 120);
        assert_eq!(back["kind"], "notice");
    }

    #[test]
    fn a_phones_name_is_kept_short_and_plain() {
        assert_eq!(label_of("  iPhone · Safari "), "iPhone · Safari");
        assert_eq!(label_of("a\u{7}b"), "ab");
        assert_eq!(label_of(""), "A phone or browser");
        assert_eq!(label_of(&"x".repeat(100)).chars().count(), MAX_LABEL_CHARS);
    }
}
