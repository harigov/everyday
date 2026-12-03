//! What the router and the client agree on, written once.
//!
//! The `/v1` API has two ends that are built from this workspace together --
//! [`crate::routes`] answers and [`crate::client`] asks -- and until now each
//! wrote down the handshake's shapes, the paths and the header names for itself.
//! Two copies of a wire shape drift in exactly the way nothing catches: a field
//! added on one side that the other never reads, a path mistyped in one place.
//! Here is the single copy.
//!
//! Each shared type derives both directions, and the serde attributes are the
//! union of what the two sides needed: a field the client tolerated missing
//! carries `#[serde(default)]`, which has no effect on what is written. The
//! tests at the foot pin the JSON both ways, so a change to the wire is a test
//! that has to be edited on purpose.

use jatayu_service::ctx::Scope;
use jatayu_service::events::{Change, MeetingOffer, Notification};
use serde::{Deserialize, Serialize};

/// The routes, as patterns for the router and builders for the client.
///
/// A name ending in `_ROUTE` is the pattern axum registers, with its
/// `{placeholders}`; a function builds the path a client requests.
pub mod path {
    use std::fmt::Display;

    pub const HELLO: &str = "/v1/hello";
    pub const PAIR: &str = "/v1/pair";
    pub const EVENTS: &str = "/v1/events";
    pub const VOICE: &str = "/v1/voice";
    /// Dictation from a desktop connected from another computer: its
    /// microphone up, the words down. See `crate::dictation`.
    pub const DICTATION: &str = "/v1/dictation";
    /// Listen: something read aloud by this computer's voice, played on the
    /// connected desktop's speakers. See `crate::listen`.
    pub const LISTEN: &str = "/v1/listen";
    /// A paired desktop lending its desk -- opening, media, typing, asking --
    /// for as long as it is connected. See `crate::desk`.
    pub const DESK: &str = "/v1/desk";
    /// Sign in by name and password on a server holding several people's
    /// vaults, and get a device token. See `crate::host`.
    pub const LOGIN: &str = "/v1/login";
    /// Join a server with an invitation code, choosing one's own password.
    pub const ENROLL: &str = "/v1/enroll";
    /// Where a mail provider sends somebody back after they signed in to it
    /// from another device: the server finishes the sign-in it began.
    pub const OAUTH_CALLBACK: &str = "/v1/oauth/callback";
    /// The administrator's routes, under this prefix. See `crate::admin`.
    pub const ADMIN: &str = "/v1/admin";
    pub const SCREENTIME_HELLO: &str = "/v1/screentime/hello";
    pub const SCREENTIME_HEARTBEATS: &str = "/v1/screentime/heartbeats";
    /// The browser extension's routes beyond screen time: see `crate::extension`.
    pub const EXTENSION_LINK: &str = "/v1/extension/link";
    pub const EXTENSION_NOTE: &str = "/v1/extension/note";
    pub const EXTENSION_ASK: &str = "/v1/extension/ask";
    pub const HEALTH_PUSH_ROUTE: &str = "/v1/health/hae/{source}";
    pub const CALL_ROUTE: &str = "/v1/call/{name}";
    pub const STREAM_ROUTE: &str = "/v1/stream/{name}";
    pub const BLOB: &str = "/v1/blob";
    pub const BLOB_ROUTE: &str = "/v1/blob/{id}";
    pub const MAIL_BODY_ROUTE: &str = "/v1/mail/body/{id}";
    pub const MAIL_PART_ROUTE: &str = "/v1/mail/part/{message_id}/{identifier}";
    pub const MAIL_IMAGE_ROUTE: &str = "/v1/mail/img/{message_id}/{token}";
    pub const MAIL_IMAGE_LEGACY_ROUTE: &str = "/v1/mail/img/{token}";
    pub const NEWS_BODY_ROUTE: &str = "/v1/news/body/{story}";
    pub const NEWS_IMAGE_ROUTE: &str = "/v1/news/img/{story}/{token}";
    pub const FILE_ROUTE: &str = "/v1/files/file/{id}";
    pub const UPLOAD_ROUTE: &str = "/v1/files/upload/{upload}";

    pub fn call(name: impl Display) -> String {
        format!("/v1/call/{name}")
    }

    pub fn stream(name: impl Display) -> String {
        format!("/v1/stream/{name}")
    }

    pub fn blob(id: impl Display) -> String {
        format!("/v1/blob/{id}")
    }

    pub fn file(id: impl Display) -> String {
        format!("/v1/files/file/{id}")
    }

    /// Without the `?offset=` the caller appends, and with `upload` already
    /// encoded for a path segment.
    pub fn upload(upload: impl Display) -> String {
        format!("/v1/files/upload/{upload}")
    }

    pub fn mail_body(id: impl Display) -> String {
        format!("/v1/mail/body/{id}")
    }

    pub fn mail_part(message_id: impl Display, identifier: impl Display) -> String {
        format!("/v1/mail/part/{message_id}/{identifier}")
    }

    pub fn mail_image(message_id: impl Display, token: impl Display) -> String {
        format!("/v1/mail/img/{message_id}/{token}")
    }

    pub fn news_body(story: impl Display) -> String {
        format!("/v1/news/body/{story}")
    }

    pub fn news_image(story: impl Display, token: impl Display) -> String {
        format!("/v1/news/img/{story}/{token}")
    }
}

/// The header names the two ends use, in the lower case HTTP/2 sends them in.
///
/// A phone and a computer are updated one at a time, so either end may be a
/// copy of the app from before a rename, still speaking under its old name
/// ([`jatayu_core::legacy::Former`]). A server reads every name a header
/// has had (`protocol_names`, `request_names`); a client sends the protocol
/// under the previous name as well (`PREVIOUS_PROTOCOL`).
pub mod headers {
    use jatayu_core::legacy::{FORMERS, Former};

    /// Which build of the command table the sender speaks.
    pub const PROTOCOL: &str = "x-jatayu-protocol";
    /// The same, under the name the build before this one read it by: sent
    /// beside [`PROTOCOL`] so a server that has not been updated yet still
    /// sees which protocol this copy speaks, and answers with which side to
    /// update rather than that nothing was said. Only the newest former name:
    /// a server older than that is older than the protocol as well, and is
    /// told to update by the number it does not know, under whichever name.
    pub const PREVIOUS_PROTOCOL: &str = FORMERS[0].protocol_header;
    /// A write's id, which is what makes a retry safe.
    pub const REQUEST: &str = "x-jatayu-request";
    /// The paired device's own id, so a client is not told about its own writes.
    pub const CLIENT: &str = "x-jatayu-client";
    /// Present on a browser's mutating requests: a cross-site form cannot send it.
    pub const WEB: &str = "x-jatayu-web";
    /// Which window of a paired device made a call -- `local` for its main
    /// window, `window:app-todo` for an app's own -- so the change it makes is
    /// stamped `{device}#{window}` and reaches the device's other windows
    /// (see `jatayu_service::Ctx::origin`). Only an origin suffix: never an
    /// identity, never a scope. Validated by [`window_value`].
    pub const WINDOW: &str = "x-jatayu-window";

    /// A [`WINDOW`] header's value, if it is one a window could have sent:
    /// 1 to 48 characters of `[A-Za-z0-9:_.-]`. Anything else -- empty, too
    /// long, a `#` that could forge another device's prefix -- is ignored.
    pub fn window_value(raw: &str) -> Option<&str> {
        let ok = !raw.is_empty()
            && raw.len() <= 48
            && raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'.' | b'-'));
        ok.then_some(raw)
    }

    /// Every name the protocol header has had, the current one first and then
    /// each former name's, newest first.
    pub fn protocol_names() -> impl Iterator<Item = &'static str> {
        with_former(PROTOCOL, |f| f.protocol_header)
    }

    /// Every name a write's id has been sent under, the current one first. A
    /// phone from before a rename that speaks the same protocol is answered,
    /// so its retries must still be recognised as retries.
    pub fn request_names() -> impl Iterator<Item = &'static str> {
        with_former(REQUEST, |f| f.request_header)
    }

    /// `current`, then the name each former generation gave the same header,
    /// skipping one that had none.
    fn with_former(
        current: &'static str,
        name: fn(&Former) -> &'static str,
    ) -> impl Iterator<Item = &'static str> {
        std::iter::once(current).chain(FORMERS.into_iter().map(name).filter(|n| !n.is_empty()))
    }
}

/// Say which protocol this build speaks, under its own name and the previous
/// one, so a server from before the rename answers with which side to update.
pub fn protocol_headers(request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    let protocol = jatayu_service::PROTOCOL.to_string();
    request.header(headers::PROTOCOL, protocol.clone()).header(headers::PREVIOUS_PROTOCOL, protocol)
}

/// What a server says about itself before anybody has paired.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub name: String,
    pub protocol: u32,
    pub fingerprint: String,
    pub locked: bool,
    /// Is there an unused pairing code outstanding? A client that pastes a URL
    /// whose code has expired should be told that rather than "bad code".
    #[serde(default)]
    pub pairing: bool,
    /// A server holding several people's vaults: a client signs in by name
    /// and password ([`LoginRequest`]) rather than pairing with a code, and
    /// `locked` says nothing about anybody. `false` on every personal server,
    /// and from every server older than this field -- and left out of a
    /// personal server's answer, which stays exactly what it always was.
    #[serde(default, skip_serializing_if = "is_false")]
    pub multi_user: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// What a client sends to spend a pairing code.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequest {
    pub code: String,
    pub device_name: String,
    #[serde(default)]
    pub scopes: Vec<Scope>,
}

/// What a spent pairing code buys.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paired {
    pub token: String,
    pub device_id: String,
    /// A client has never read this -- it checked the protocol on [`Hello`]
    /// first -- so a server that left it out is still understood.
    #[serde(default)]
    pub protocol: u32,
    /// Whom the token belongs to on a server holding several people's
    /// vaults -- their sign-in name -- for the client's list of connections.
    /// `None` from a personal server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
}

/// Signing in on a server holding several people's vaults: one Argon2 run
/// against the named person's vault, and a device token for this device.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub user: String,
    pub password: String,
    pub device_name: String,
    /// Pair as a desk of theirs (a desktop app they sit at): the assistant
    /// may use its screen and keys while they do.
    #[serde(default)]
    pub desktop: bool,
    /// The device id of this device's previous row on this server, revoked
    /// by the server once the new sign-in succeeds. Without it every sign-in
    /// by name leaves the last one's device row (and any device-unlock wrap
    /// on it) behind, dead, because the client only forgets the old token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
}

/// Joining a server with an invitation: the invited person chooses their
/// password here, and the server makes their vault under it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrollRequest {
    pub code: String,
    pub password: String,
    pub device_name: String,
    #[serde(default)]
    pub desktop: bool,
    /// The joining device's time zone (IANA), for the person's own days.
    #[serde(default)]
    pub timezone: Option<String>,
}

/// What joining answers: a device token as pairing does, and the recovery
/// code -- shown once, never again, and never kept by the server.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Enrolled {
    #[serde(flatten)]
    pub paired: Paired,
    pub recovery_code: String,
}

/// How the server reaches a person while their vault is locked, as they are
/// shown it: the topic to subscribe to in the ntfy app, the server it is on,
/// their email address, and what the administrator has switched on, so a
/// screen hides what cannot work. Left out of nothing: every field is read
/// with a default, so an older client reads a newer server's answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactView {
    #[serde(default)]
    pub ntfy_topic: Option<String>,
    /// The administrator's ntfy address, for "add this topic in the app".
    #[serde(default)]
    pub ntfy_server: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub remind_hours: Option<u32>,
    #[serde(default)]
    pub ntfy_available: bool,
    #[serde(default)]
    pub email_available: bool,
    #[serde(default)]
    pub server_name: String,
}

/// What a person asks to change about how the server reaches them. A field
/// left out is left alone: `ntfy` true makes a topic if there is none and
/// false removes it, an empty `email` clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetContact {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ntfy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_hours: Option<u32>,
}

/// One thing the server has to say, in the shape a client reads.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ServerEvent {
    Notify(Notification),
    Changed(Change),
    LockState { locked: bool },
    MeetingOffer(MeetingOffer),
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hello_is_camel_case_and_a_missing_pairing_flag_is_false() {
        let hello = Hello {
            name: "desk".into(),
            protocol: 7,
            fingerprint: "ab".into(),
            locked: true,
            pairing: true,
            multi_user: false,
        };
        let wire =
            json!({"name":"desk","protocol":7,"fingerprint":"ab","locked":true,"pairing":true});
        assert_eq!(serde_json::to_value(&hello).unwrap(), wire);
        let back: Hello = serde_json::from_value(wire).unwrap();
        assert!(back.pairing && back.locked && back.protocol == 7);
        let older: Hello = serde_json::from_value(
            json!({"name":"desk","protocol":7,"fingerprint":"ab","locked":false}),
        )
        .unwrap();
        assert!(!older.pairing);
    }

    #[test]
    fn a_pair_request_serialises_as_the_client_always_sent_it() {
        let request = PairRequest { code: "K".into(), device_name: "phone".into(), scopes: vec![] };
        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            r#"{"code":"K","deviceName":"phone","scopes":[]}"#
        );
        let back: PairRequest =
            serde_json::from_value(json!({"code":"K","deviceName":"phone"})).unwrap();
        assert!(back.scopes.is_empty());
    }

    #[test]
    fn paired_is_camel_case_and_tolerates_a_missing_protocol() {
        let paired = Paired { token: "t".into(), device_id: "d".into(), protocol: 3, user: None };
        let wire = json!({"token":"t","deviceId":"d","protocol":3});
        assert_eq!(serde_json::to_value(&paired).unwrap(), wire);
        let back: Paired = serde_json::from_value(wire).unwrap();
        assert_eq!((back.token.as_str(), back.device_id.as_str(), back.protocol), ("t", "d", 3));
        let older: Paired = serde_json::from_value(json!({"token":"t","deviceId":"d"})).unwrap();
        assert_eq!(older.protocol, 0);
    }

    /// A personal server's handshake carries no trace of there being any
    /// other kind: `multiUser` is left out unless it is true, so every client
    /// that ever read this answer reads the same bytes.
    #[test]
    fn hello_says_multi_user_only_when_it_is() {
        let mut hello = Hello {
            name: "desk".into(),
            protocol: 7,
            fingerprint: "ab".into(),
            locked: true,
            pairing: false,
            multi_user: true,
        };
        assert_eq!(
            serde_json::to_value(&hello).unwrap(),
            json!({"name":"desk","protocol":7,"fingerprint":"ab","locked":true,
                   "pairing":false,"multiUser":true})
        );
        let back: Hello = serde_json::from_value(serde_json::to_value(&hello).unwrap()).unwrap();
        assert!(back.multi_user);
        hello.multi_user = false;
        assert!(serde_json::to_value(&hello).unwrap().get("multiUser").is_none());
        let older: Hello = serde_json::from_value(
            json!({"name":"desk","protocol":7,"fingerprint":"ab","locked":false}),
        )
        .unwrap();
        assert!(!older.multi_user);
    }

    #[test]
    fn paired_names_its_person_only_on_a_shared_server() {
        let paired = Paired {
            token: "t".into(),
            device_id: "d".into(),
            protocol: 3,
            user: Some("ada".into()),
        };
        assert_eq!(
            serde_json::to_value(&paired).unwrap(),
            json!({"token":"t","deviceId":"d","protocol":3,"user":"ada"})
        );
        let back: Paired = serde_json::from_value(serde_json::to_value(&paired).unwrap()).unwrap();
        assert_eq!(back.user.as_deref(), Some("ada"));
    }

    #[test]
    fn signing_in_and_joining_are_camel_case_and_default_what_a_client_may_leave_out() {
        let login: LoginRequest =
            serde_json::from_value(json!({"user":"ada","password":"p","deviceName":"laptop"}))
                .unwrap();
        assert_eq!((login.user.as_str(), login.device_name.as_str()), ("ada", "laptop"));
        assert!(!login.desktop);

        let enroll: EnrollRequest =
            serde_json::from_value(json!({"code":"C","password":"p","deviceName":"phone"}))
                .unwrap();
        assert!(!enroll.desktop && enroll.timezone.is_none());
        let zoned: EnrollRequest = serde_json::from_value(
            json!({"code":"C","password":"p","deviceName":"phone","timezone":"Asia/Kolkata"}),
        )
        .unwrap();
        assert_eq!(zoned.timezone.as_deref(), Some("Asia/Kolkata"));
    }

    /// What joining answers is a pairing's answer with the recovery code
    /// beside it, flat: a client that reads a `Paired` from it still can.
    #[test]
    fn enrolled_is_a_paired_with_a_recovery_code_beside_it() {
        let enrolled = Enrolled {
            paired: Paired {
                token: "t".into(),
                device_id: "d".into(),
                protocol: 3,
                user: Some("ada".into()),
            },
            recovery_code: "ABCD-EFGH".into(),
        };
        let wire = json!({"token":"t","deviceId":"d","protocol":3,"user":"ada",
                          "recoveryCode":"ABCD-EFGH"});
        assert_eq!(serde_json::to_value(&enrolled).unwrap(), wire);
        let as_paired: Paired = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(as_paired.token, "t");
        let back: Enrolled = serde_json::from_value(wire).unwrap();
        assert_eq!(back.recovery_code, "ABCD-EFGH");
    }

    #[test]
    fn the_multi_user_paths_are_where_the_clients_expect() {
        assert_eq!(path::LOGIN, "/v1/login");
        assert_eq!(path::ENROLL, "/v1/enroll");
        assert_eq!(path::OAUTH_CALLBACK, "/v1/oauth/callback");
        assert_eq!(path::ADMIN, "/v1/admin");
    }

    #[test]
    fn an_event_is_tagged_by_type_in_camel_case() {
        let wire = json!({"type":"lockState","locked":true});
        let event: ServerEvent = serde_json::from_value(wire.clone()).unwrap();
        assert!(matches!(event, ServerEvent::LockState { locked: true }));
        assert_eq!(serde_json::to_value(&event).unwrap(), wire);
    }

    #[test]
    fn the_paths_and_their_patterns_agree() {
        assert_eq!(path::call("status"), "/v1/call/status");
        assert_eq!(path::blob("abc"), "/v1/blob/abc");
        assert_eq!(path::mail_part("m", "i"), "/v1/mail/part/m/i");
        assert_eq!(path::news_image("s", "t"), "/v1/news/img/s/t");
        assert_eq!(path::CALL_ROUTE.replace("{name}", "status"), path::call("status"));
        assert_eq!(path::BLOB_ROUTE.replace("{id}", "abc"), path::blob("abc"));
        assert_eq!(headers::PROTOCOL, "x-jatayu-protocol");
    }

    /// A window header is an origin suffix a window could have sent, and
    /// nothing that could forge another device's origin or break a header.
    #[test]
    fn a_window_value_is_only_what_a_window_could_have_sent() {
        assert_eq!(headers::window_value("local"), Some("local"));
        assert_eq!(headers::window_value("window:app-todo"), Some("window:app-todo"));
        assert_eq!(headers::window_value("a_b.c-d:9"), Some("a_b.c-d:9"));
        let longest = "x".repeat(48);
        assert_eq!(headers::window_value(&longest), Some(longest.as_str()));
        let too_long = "x".repeat(49);
        for refused in
            ["", "device#local", "has space", "new\nline", "ünï", "a/b", too_long.as_str()]
        {
            assert_eq!(headers::window_value(refused), None, "{refused:?}");
        }
        assert_eq!(headers::WINDOW, "x-jatayu-window");
        assert_eq!(path::DESK, "/v1/desk");
        assert_eq!(path::DICTATION, "/v1/dictation");
        assert_eq!(path::LISTEN, "/v1/listen");
    }

    /// A server reads a header under every name it has had, the current one
    /// first; a client also says its protocol under the previous name, which
    /// is the one a server not yet updated looks for.
    #[test]
    fn every_name_a_header_had_is_read_and_the_previous_one_is_sent() {
        assert_eq!(
            headers::protocol_names().collect::<Vec<_>>(),
            ["x-jatayu-protocol", "x-karmayoga-protocol", "x-everyday-protocol"]
        );
        assert_eq!(
            headers::request_names().collect::<Vec<_>>(),
            ["x-jatayu-request", "x-karmayoga-request", "x-everyday-request"]
        );
        assert_eq!(headers::PREVIOUS_PROTOCOL, "x-karmayoga-protocol");

        let request =
            protocol_headers(reqwest::Client::new().get("http://127.0.0.1:9/")).build().unwrap();
        let protocol = jatayu_service::PROTOCOL.to_string();
        for name in [headers::PROTOCOL, headers::PREVIOUS_PROTOCOL] {
            assert_eq!(
                request.headers().get(name).and_then(|v| v.to_str().ok()),
                Some(protocol.as_str()),
                "{name}"
            );
        }
    }

    #[test]
    fn a_contact_is_camel_case_and_reads_from_an_older_answer() {
        let view = ContactView {
            ntfy_topic: Some("t".into()),
            ntfy_server: Some("https://ntfy.example".into()),
            email: None,
            remind_hours: Some(4),
            ntfy_available: true,
            email_available: false,
            server_name: "Home".into(),
        };
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            json!({"ntfyTopic":"t","ntfyServer":"https://ntfy.example","email":null,
                   "remindHours":4,"ntfyAvailable":true,"emailAvailable":false,
                   "serverName":"Home"})
        );
        let older: ContactView = serde_json::from_value(json!({})).unwrap();
        assert_eq!(older, ContactView::default());
        let set: SetContact = serde_json::from_value(json!({"ntfy":true})).unwrap();
        assert_eq!(set, SetContact { ntfy: Some(true), ..SetContact::default() });
        assert_eq!(serde_json::to_value(SetContact::default()).unwrap(), json!({}));
    }
}
