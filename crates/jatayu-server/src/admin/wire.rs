//! What the administrator's routes say and are asked, written once.
//!
//! The router answers these shapes, the app's typed administrator client
//! ([`crate::client::AdminClient`]) reads them, and the page in the app mirrors
//! them by hand (`ui/src/lib/admin.ts`). There is no field here for the name
//! of a file, a count of entries, an address of somebody's, a prompt, or an
//! endpoint a person chose: the administrator sees names, sizes, dates and
//! devices, never contents. A test pins the key set of every answer, so
//! adding a field is a decision somebody has to write down.
//!
//! [`AdminOp`] is the closed list of things the app's shell may ask on the
//! administrator's behalf. It maps each to one fixed method, path and body, so
//! the page can never name a path of its own, and the table is a plain function
//! a test can read.

use jatayu_core::llm::{ModelSettings, ModelSlot};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How long an id in a path may be.
const MAX_ID_LEN: usize = 64;

/// The longest an invitation may last, in days.
pub const MAX_INVITE_DAYS: u32 = 90;

/// A handle as the directory writes it (lower-case letters and digits, then
/// those and `.`, `_` and `-`, at most 32), and one that starts with a letter
/// or a digit.
///
/// The directory's own rule, plus the start: a handle becomes a path segment
/// in a request, and `..` must never be one. Strict also because the handle
/// ends up in links and log lines. The command line checks the first part;
/// the page checks both before asking.
pub fn valid_handle(handle: &str) -> bool {
    jatayu_vault::users::valid_handle(handle)
        && handle.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// A device's or a token's id as a path segment: letters, digits, `_` and `-`,
/// 1 to 64 of them.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

// ---- answers ----------------------------------------------------------------

/// Where somebody is in joining.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdminState {
    Invited,
    Active,
    Disabled,
}

/// How much room a person's vault and files take on the disk, measured from
/// file sizes alone -- never from opening anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageUse {
    pub vault_bytes: u64,
    pub files_bytes: u64,
    pub measured_at: Timestamp,
}

/// One person, as the directory, the device list and the disk know them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminUser {
    pub handle: String,
    pub display_name: String,
    pub state: AdminState,
    #[serde(default)]
    pub invite_expires_at: Option<Timestamp>,
    #[serde(default)]
    pub disabled_since: Option<Timestamp>,
    pub is_admin: bool,
    pub created_at: Timestamp,
    /// Only set at a password sign-in.
    #[serde(default)]
    pub last_login: Option<Timestamp>,
    /// The latest any of their devices was seen.
    #[serde(default)]
    pub last_seen: Option<Timestamp>,
    pub devices: u32,
    /// Whether their vault is open on the server right now. A runtime fact,
    /// not a content one: a vault nobody has signed in to since the server
    /// started is locked.
    pub open: bool,
    /// Whether some device of theirs holds a key that reopens the vault after
    /// a restart by itself.
    pub device_unlock: bool,
    #[serde(default)]
    pub storage: Option<StorageUse>,
}

/// One device of a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminDevice {
    pub id: String,
    pub name: String,
    pub desktop: bool,
    pub created: Timestamp,
    pub last_seen: Timestamp,
    pub expired: bool,
    /// Whether this device can reopen the person's vault after a restart.
    pub unlock: bool,
}

/// What an invitation answers. The code is shown once and never kept: the
/// directory holds only a fingerprint of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invited {
    pub handle: String,
    pub display_name: String,
    pub code: String,
    pub expires_at: Timestamp,
    /// Who it was, by id, when the directory said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<jatayu_core::id::UserId>,
    /// A link the server built, when it knew its own address; the app builds
    /// its own from the address it actually reached the server by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// What the server is, as the app asks it before and between everything else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub protocol: u32,
    pub started_at: Timestamp,
}

/// How the request was let in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Via {
    Token,
    Socket,
}

/// `GET /whoami`: whether a token is good, cheaply, and which server it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Whoami {
    /// The token's name; empty over the socket, which has none.
    pub token_name: String,
    pub via: Via,
    pub server: ServerInfo,
}

/// How many people are in which state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeopleCount {
    pub total: u32,
    pub active: u32,
    pub invited: u32,
    pub disabled: u32,
    pub open: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemVaultInfo {
    pub unlocked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedModelsInfo {
    /// Which slots the server has a model set for.
    pub slots: Vec<ModelSlot>,
    /// Whether the assistant's model could be used right now: the system
    /// vault is open and the model has what it needs.
    pub usable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupBrief {
    pub configured: bool,
    /// How many people's last backup failed.
    pub failing: u32,
}

/// Room on the disk the server's data is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub free: u64,
    /// Left out when the platform does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

/// `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub server: ServerInfo,
    pub people: PeopleCount,
    pub system_vault: SystemVaultInfo,
    pub shared_models: SharedModelsInfo,
    pub backup: BackupBrief,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<Disk>,
}

/// One administrator's token, never the token itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminToken {
    pub id: String,
    pub name: String,
    pub created: Timestamp,
    pub last_seen: Timestamp,
    /// Whether this is the token the request carried.
    pub current: bool,
}

/// How one person's backups are going, from the clear-text status file the
/// backup writes -- never from the person's vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupLine {
    pub handle: String,
    #[serde(default)]
    pub last_attempt: Option<Timestamp>,
    #[serde(default)]
    pub last_success: Option<Timestamp>,
    /// At most 200 characters.
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub failing_since: Option<Timestamp>,
    /// Whether their vault is open. A person who is locked since a restart
    /// may have a stale line.
    pub open: bool,
}

/// `GET /backups`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupOverview {
    pub configured: bool,
    pub enabled: bool,
    /// [`jatayu_core::backup::Destination::label`]: never a credential.
    #[serde(default)]
    pub destination: Option<String>,
    #[serde(default)]
    pub every_hours: Option<u32>,
    #[serde(default)]
    pub keep: Option<u32>,
    pub people: Vec<BackupLine>,
}

/// One person's month of shared AI, as counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageLine {
    pub handle: String,
    pub calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub limit_tokens: Option<u64>,
}

/// `GET /usage`: what the backend of this server measured, or `available:
/// false` while nothing measures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageOverview {
    pub available: bool,
    /// `2026-11`.
    pub month: String,
    pub people: Vec<UsageLine>,
}

/// What a server backend that measures hands the usage route: the month and
/// each person's counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub month: String,
    pub people: Vec<UsageLine>,
}

// ---- what the shell may ask ---------------------------------------------------

/// What the shell asks the person to confirm natively before it sends an
/// operation. A script in a window can press any button a page has, so the
/// page's own dialogs prove nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmKind {
    Invite,
    Reinvite,
    Enable,
    Disable,
    Remove,
    RevokeDevice,
    RevokeToken,
    /// Only when an endpoint or base address changes -- the shell compares
    /// with what the server has.
    SaveModels,
    SetModelKey,
    ClearModelKey,
}

/// Everything the app may ask of the administrator's routes. A closed list:
/// the webview never names a path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AdminOp {
    Whoami,
    Health,
    Users,
    Invite {
        handle: String,
        #[serde(default)]
        display_name: Option<String>,
        #[serde(default)]
        days: Option<u32>,
        /// The address the one inviting wants the link to name, when it is
        /// not the one this computer reached the server by. Not sent to the
        /// server, which does not know its own public address: the shell
        /// composes the link from it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
    Reinvite {
        handle: String,
        /// As for [`AdminOp::Invite`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
    Disable {
        handle: String,
    },
    Enable {
        handle: String,
    },
    Remove {
        handle: String,
    },
    Devices {
        handle: String,
    },
    RevokeDevice {
        handle: String,
        device_id: String,
    },
    Tokens,
    RevokeToken {
        id: String,
        /// Revoking the token the request carries needs this -- the page
        /// sets it only after its own stronger confirmation.
        #[serde(default)]
        force: bool,
    },
    Models,
    SaveModels {
        /// Boxed: the settings are by far the largest thing any operation
        /// carries, and every other one is a handle or two.
        settings: Box<ModelSettings>,
    },
    SetModelKey {
        tier: ModelSlot,
        key: String,
    },
    ClearModelKey {
        tier: ModelSlot,
    },
    Backups,
    Usage,
}

/// What [`AdminOp::route`] answers: the method, the path and the body.
pub type Route = (axum::http::Method, String, Option<Value>);

fn admin_path(rest: &str) -> String {
    format!("{}{rest}", crate::wire::path::ADMIN)
}

fn handle_path(handle: &str) -> Result<String, String> {
    if valid_handle(handle) {
        Ok(handle.to_string())
    } else {
        Err("that is not a name anybody can sign in as".to_string())
    }
}

fn id_path(id: &str) -> Result<String, String> {
    if valid_id(id) { Ok(id.to_string()) } else { Err("that is not an id".to_string()) }
}

fn slot_word(slot: ModelSlot) -> Result<String, String> {
    match serde_json::to_value(slot) {
        Ok(Value::String(word)) => Ok(word),
        _ => Err("that is not a model slot".to_string()),
    }
}

impl AdminOp {
    /// The one request this operation is, or why it is not one. A handle or
    /// an id that is not a plain name never reaches a path.
    pub fn route(&self) -> Result<Route, String> {
        use axum::http::Method as M;
        Ok(match self {
            Self::Whoami => (M::GET, admin_path("/whoami"), None),
            Self::Health => (M::GET, admin_path("/health"), None),
            Self::Users => (M::GET, admin_path("/users"), None),
            Self::Invite { handle, display_name, days, .. } => {
                handle_path(handle)?;
                if days.is_some_and(|d| d == 0 || d > MAX_INVITE_DAYS) {
                    return Err(format!("an invitation lasts 1 to {MAX_INVITE_DAYS} days"));
                }
                let mut body = json!({ "handle": handle });
                if let Some(name) = display_name {
                    body["displayName"] = json!(name);
                }
                if let Some(days) = days {
                    body["days"] = json!(days);
                }
                (M::POST, admin_path("/users"), Some(body))
            }
            Self::Reinvite { handle, .. } => {
                (M::POST, admin_path(&format!("/users/{}/invite", handle_path(handle)?)), None)
            }
            Self::Disable { handle } => {
                (M::POST, admin_path(&format!("/users/{}/disable", handle_path(handle)?)), None)
            }
            Self::Enable { handle } => {
                (M::POST, admin_path(&format!("/users/{}/enable", handle_path(handle)?)), None)
            }
            Self::Remove { handle } => {
                (M::DELETE, admin_path(&format!("/users/{}", handle_path(handle)?)), None)
            }
            Self::Devices { handle } => {
                (M::GET, admin_path(&format!("/users/{}/devices", handle_path(handle)?)), None)
            }
            Self::RevokeDevice { handle, device_id } => (
                M::DELETE,
                admin_path(&format!(
                    "/users/{}/devices/{}",
                    handle_path(handle)?,
                    id_path(device_id)?
                )),
                None,
            ),
            Self::Tokens => (M::GET, admin_path("/tokens"), None),
            Self::RevokeToken { id, force } => {
                let mut path = admin_path(&format!("/tokens/{}", id_path(id)?));
                if *force {
                    path.push_str("?force=true");
                }
                (M::DELETE, path, None)
            }
            Self::Models => (M::GET, admin_path("/models"), None),
            Self::SaveModels { settings } => {
                let settings = serde_json::to_value(settings).map_err(|e| e.to_string())?;
                (M::PUT, admin_path("/models"), Some(json!({ "settings": settings })))
            }
            Self::SetModelKey { tier, key } => (
                M::PUT,
                admin_path("/models/key"),
                Some(json!({ "tier": slot_word(*tier)?, "key": key })),
            ),
            Self::ClearModelKey { tier } => {
                (M::DELETE, admin_path(&format!("/models/key/{}", slot_word(*tier)?)), None)
            }
            Self::Backups => (M::GET, admin_path("/backups"), None),
            Self::Usage => (M::GET, admin_path("/usage"), None),
        })
    }

    /// What the shell asks about natively before sending this, if anything.
    /// Reads are never asked about.
    pub fn confirm(&self) -> Option<ConfirmKind> {
        match self {
            Self::Whoami
            | Self::Health
            | Self::Users
            | Self::Devices { .. }
            | Self::Tokens
            | Self::Models
            | Self::Backups
            | Self::Usage => None,
            Self::Invite { .. } => Some(ConfirmKind::Invite),
            Self::Reinvite { .. } => Some(ConfirmKind::Reinvite),
            Self::Enable { .. } => Some(ConfirmKind::Enable),
            Self::Disable { .. } => Some(ConfirmKind::Disable),
            Self::Remove { .. } => Some(ConfirmKind::Remove),
            Self::RevokeDevice { .. } => Some(ConfirmKind::RevokeDevice),
            Self::RevokeToken { .. } => Some(ConfirmKind::RevokeToken),
            Self::SaveModels { .. } => Some(ConfirmKind::SaveModels),
            Self::SetModelKey { .. } => Some(ConfirmKind::SetModelKey),
            Self::ClearModelKey { .. } => Some(ConfirmKind::ClearModelKey),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Method;

    fn ts() -> Timestamp {
        "2026-11-01T00:00:00Z".parse().unwrap()
    }

    fn every_op() -> Vec<AdminOp> {
        vec![
            AdminOp::Whoami,
            AdminOp::Health,
            AdminOp::Users,
            AdminOp::Invite {
                handle: "alma".into(),
                display_name: Some("Alma".into()),
                days: Some(3),
                host: Some("laptop.tail1234.ts.net:7397".into()),
            },
            AdminOp::Reinvite { handle: "alma".into(), host: None },
            AdminOp::Disable { handle: "alma".into() },
            AdminOp::Enable { handle: "alma".into() },
            AdminOp::Remove { handle: "alma".into() },
            AdminOp::Devices { handle: "alma".into() },
            AdminOp::RevokeDevice { handle: "alma".into(), device_id: "d-1".into() },
            AdminOp::Tokens,
            AdminOp::RevokeToken { id: "t_1".into(), force: false },
            AdminOp::Models,
            AdminOp::SaveModels { settings: Box::default() },
            AdminOp::SetModelKey { tier: ModelSlot::Medium, key: "k".into() },
            AdminOp::ClearModelKey { tier: ModelSlot::Large },
            AdminOp::Backups,
            AdminOp::Usage,
        ]
    }

    #[test]
    fn handles_are_the_directorys_rule() {
        for good in ["alma", "a", "a.b_c-d", "0abc", &"a".repeat(32)] {
            assert!(valid_handle(good), "{good}");
        }
        for bad in ["", "Alma", "../x", "a/b", ".a", "-a", "_a", "a b", &"a".repeat(33), "ä"] {
            assert!(!valid_handle(bad), "{bad}");
        }
    }

    #[test]
    fn ids_are_plain() {
        assert!(valid_id("d-1_A"));
        assert!(valid_id(&"x".repeat(64)));
        for bad in ["", "a/b", "..", "a b", "a?x=1", &"x".repeat(65)] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn every_operation_is_one_fixed_request() {
        let table: Vec<(AdminOp, Method, &str)> = vec![
            (AdminOp::Whoami, Method::GET, "/v1/admin/whoami"),
            (AdminOp::Health, Method::GET, "/v1/admin/health"),
            (AdminOp::Users, Method::GET, "/v1/admin/users"),
            (
                AdminOp::Invite {
                    handle: "alma".into(),
                    display_name: None,
                    days: None,
                    host: None,
                },
                Method::POST,
                "/v1/admin/users",
            ),
            (
                AdminOp::Reinvite { handle: "alma".into(), host: None },
                Method::POST,
                "/v1/admin/users/alma/invite",
            ),
            (
                AdminOp::Disable { handle: "alma".into() },
                Method::POST,
                "/v1/admin/users/alma/disable",
            ),
            (
                AdminOp::Enable { handle: "alma".into() },
                Method::POST,
                "/v1/admin/users/alma/enable",
            ),
            (AdminOp::Remove { handle: "alma".into() }, Method::DELETE, "/v1/admin/users/alma"),
            (
                AdminOp::Devices { handle: "alma".into() },
                Method::GET,
                "/v1/admin/users/alma/devices",
            ),
            (
                AdminOp::RevokeDevice { handle: "alma".into(), device_id: "d-1".into() },
                Method::DELETE,
                "/v1/admin/users/alma/devices/d-1",
            ),
            (AdminOp::Tokens, Method::GET, "/v1/admin/tokens"),
            (
                AdminOp::RevokeToken { id: "t1".into(), force: false },
                Method::DELETE,
                "/v1/admin/tokens/t1",
            ),
            (
                AdminOp::RevokeToken { id: "t1".into(), force: true },
                Method::DELETE,
                "/v1/admin/tokens/t1?force=true",
            ),
            (AdminOp::Models, Method::GET, "/v1/admin/models"),
            (AdminOp::SaveModels { settings: Box::default() }, Method::PUT, "/v1/admin/models"),
            (
                AdminOp::SetModelKey { tier: ModelSlot::Small, key: "k".into() },
                Method::PUT,
                "/v1/admin/models/key",
            ),
            (
                AdminOp::ClearModelKey { tier: ModelSlot::Small },
                Method::DELETE,
                "/v1/admin/models/key/small",
            ),
            (AdminOp::Backups, Method::GET, "/v1/admin/backups"),
            (AdminOp::Usage, Method::GET, "/v1/admin/usage"),
        ];
        for (op, method, path) in table {
            let (m, p, _) = op.route().unwrap_or_else(|e| panic!("{op:?}: {e}"));
            assert_eq!((m, p.as_str()), (method, path), "{op:?}");
        }
    }

    #[test]
    fn an_invitation_body_carries_only_what_was_given() {
        let (_, _, body) = AdminOp::Invite {
            handle: "alma".into(),
            display_name: Some("Alma".into()),
            days: Some(3),
            // The address is the shell's to compose the link with; it never
            // goes to the server.
            host: Some("laptop.tail1234.ts.net:7397".into()),
        }
        .route()
        .unwrap();
        assert_eq!(body, Some(json!({ "handle": "alma", "displayName": "Alma", "days": 3 })));
        let (_, _, body) =
            AdminOp::Invite { handle: "alma".into(), display_name: None, days: None, host: None }
                .route()
                .unwrap();
        assert_eq!(body, Some(json!({ "handle": "alma" })));
        for days in [0, MAX_INVITE_DAYS + 1] {
            assert!(
                AdminOp::Invite {
                    handle: "alma".into(),
                    display_name: None,
                    days: Some(days),
                    host: None
                }
                .route()
                .is_err()
            );
        }
    }

    #[test]
    fn a_name_that_is_not_plain_never_reaches_a_path() {
        for bad in ["../x", "Alma", "a/b", "", &"a".repeat(33)] {
            for op in [
                AdminOp::Reinvite { handle: bad.into(), host: None },
                AdminOp::Disable { handle: bad.into() },
                AdminOp::Enable { handle: bad.into() },
                AdminOp::Remove { handle: bad.into() },
                AdminOp::Devices { handle: bad.into() },
                AdminOp::RevokeDevice { handle: bad.into(), device_id: "d".into() },
                AdminOp::Invite { handle: bad.into(), display_name: None, days: None, host: None },
            ] {
                assert!(op.route().is_err(), "{op:?}");
            }
        }
        for bad in ["../x", "a/b", "", "a?force=true", &"x".repeat(65)] {
            assert!(AdminOp::RevokeToken { id: bad.into(), force: false }.route().is_err());
            assert!(
                AdminOp::RevokeDevice { handle: "alma".into(), device_id: bad.into() }
                    .route()
                    .is_err()
            );
        }
    }

    #[test]
    fn no_route_escapes_the_administrators_prefix() {
        for op in every_op() {
            let (_, path, _) = op.route().unwrap();
            assert!(path.starts_with("/v1/admin/"), "{path}");
            assert!(!path.contains(".."), "{path}");
        }
    }

    /// An exhaustive match: a new operation does not compile until somebody
    /// says whether the shell asks about it.
    #[test]
    fn the_shell_asks_about_writes_and_never_about_reads() {
        for op in every_op() {
            let asked = match &op {
                AdminOp::Whoami
                | AdminOp::Health
                | AdminOp::Users
                | AdminOp::Devices { .. }
                | AdminOp::Tokens
                | AdminOp::Models
                | AdminOp::Backups
                | AdminOp::Usage => false,
                AdminOp::Invite { .. }
                | AdminOp::Reinvite { .. }
                | AdminOp::Disable { .. }
                | AdminOp::Enable { .. }
                | AdminOp::Remove { .. }
                | AdminOp::RevokeDevice { .. }
                | AdminOp::RevokeToken { .. }
                | AdminOp::SaveModels { .. }
                | AdminOp::SetModelKey { .. }
                | AdminOp::ClearModelKey { .. } => true,
            };
            assert_eq!(op.confirm().is_some(), asked, "{op:?}");
            // Whatever is asked about is a write, and a read is a GET.
            let (method, _, _) = op.route().unwrap();
            assert_eq!(method == Method::GET, !asked, "{op:?}");
        }
    }

    #[test]
    fn an_operation_is_spelled_the_way_the_page_spells_it() {
        let op = AdminOp::RevokeDevice { handle: "alma".into(), device_id: "d1".into() };
        assert_eq!(
            serde_json::to_value(&op).unwrap(),
            json!({ "op": "revokeDevice", "handle": "alma", "deviceId": "d1" })
        );
        for op in every_op() {
            let back: AdminOp = serde_json::from_value(serde_json::to_value(&op).unwrap()).unwrap();
            assert_eq!(back, op);
        }
        let invite: AdminOp =
            serde_json::from_value(json!({ "op": "invite", "handle": "alma", "displayName": "A" }))
                .unwrap();
        assert_eq!(
            invite,
            AdminOp::Invite {
                handle: "alma".into(),
                display_name: Some("A".into()),
                days: None,
                host: None
            }
        );
        // The address the link names rides along, and is left out when unset.
        let at: AdminOp =
            serde_json::from_value(json!({ "op": "reinvite", "handle": "alma", "host": "h:1" }))
                .unwrap();
        assert_eq!(at, AdminOp::Reinvite { handle: "alma".into(), host: Some("h:1".into()) });
        assert_eq!(
            serde_json::to_value(AdminOp::Reinvite { handle: "alma".into(), host: None }).unwrap(),
            json!({ "op": "reinvite", "handle": "alma" })
        );
        let revoke: AdminOp =
            serde_json::from_value(json!({ "op": "revokeToken", "id": "t" })).unwrap();
        assert_eq!(revoke, AdminOp::RevokeToken { id: "t".into(), force: false });
    }

    fn keys(value: &impl Serialize) -> Vec<String> {
        let mut keys: Vec<String> =
            serde_json::to_value(value).unwrap().as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    }

    /// Adding a field to what the administrator is shown is a decision, so it
    /// is a test that has to be edited. None of these has a place for a
    /// content, an address or a code hash.
    #[test]
    fn what_the_administrator_is_shown_has_exactly_these_fields() {
        let user = AdminUser {
            handle: "a".into(),
            display_name: "A".into(),
            state: AdminState::Active,
            invite_expires_at: None,
            disabled_since: None,
            is_admin: false,
            created_at: ts(),
            last_login: None,
            last_seen: None,
            devices: 1,
            open: true,
            device_unlock: false,
            storage: Some(StorageUse { vault_bytes: 1, files_bytes: 2, measured_at: ts() }),
        };
        assert_eq!(
            keys(&user),
            [
                "createdAt",
                "deviceUnlock",
                "devices",
                "disabledSince",
                "displayName",
                "handle",
                "inviteExpiresAt",
                "isAdmin",
                "lastLogin",
                "lastSeen",
                "open",
                "state",
                "storage"
            ]
        );
        assert_eq!(keys(&user.storage.unwrap()), ["filesBytes", "measuredAt", "vaultBytes"]);
        let device = AdminDevice {
            id: "d".into(),
            name: "Phone".into(),
            desktop: false,
            created: ts(),
            last_seen: ts(),
            expired: false,
            unlock: false,
        };
        assert_eq!(
            keys(&device),
            ["created", "desktop", "expired", "id", "lastSeen", "name", "unlock"]
        );
        let health = Health {
            server: ServerInfo {
                name: "n".into(),
                version: "1".into(),
                protocol: 1,
                started_at: ts(),
            },
            people: PeopleCount::default(),
            system_vault: SystemVaultInfo { unlocked: false },
            shared_models: SharedModelsInfo { slots: vec![], usable: false },
            backup: BackupBrief { configured: false, failing: 0 },
            disk: Some(Disk { free: 1, total: None }),
        };
        assert_eq!(
            keys(&health),
            ["backup", "disk", "people", "server", "sharedModels", "systemVault"]
        );
        assert_eq!(keys(&health.people), ["active", "disabled", "invited", "open", "total"]);
        assert_eq!(keys(&health.server), ["name", "protocol", "startedAt", "version"]);
        let line = BackupLine {
            handle: "a".into(),
            last_attempt: None,
            last_success: None,
            last_error: None,
            failing_since: None,
            open: false,
        };
        assert_eq!(
            keys(&line),
            ["failingSince", "handle", "lastAttempt", "lastError", "lastSuccess", "open"]
        );
        let usage = UsageLine {
            handle: "a".into(),
            calls: 1,
            input_tokens: 1,
            output_tokens: 1,
            limit_tokens: None,
        };
        assert_eq!(keys(&usage), ["calls", "handle", "inputTokens", "limitTokens", "outputTokens"]);
        let token = AdminToken {
            id: "t".into(),
            name: "n".into(),
            created: ts(),
            last_seen: ts(),
            current: true,
        };
        assert_eq!(keys(&token), ["created", "current", "id", "lastSeen", "name"]);
        let invited = Invited {
            handle: "a".into(),
            display_name: "A".into(),
            code: "C".into(),
            expires_at: ts(),
            user: None,
            link: None,
        };
        assert_eq!(keys(&invited), ["code", "displayName", "expiresAt", "handle"]);
        for value in [
            serde_json::to_string(&user).unwrap(),
            serde_json::to_string(&device).unwrap(),
            serde_json::to_string(&health).unwrap(),
            serde_json::to_string(&token).unwrap(),
        ] {
            assert!(!value.contains("codeHash") && !value.contains("code_hash"), "{value}");
        }
    }

    #[test]
    fn states_and_ways_in_are_spelled_plainly() {
        assert_eq!(serde_json::to_value(AdminState::Invited).unwrap(), json!("invited"));
        assert_eq!(serde_json::to_value(AdminState::Active).unwrap(), json!("active"));
        assert_eq!(serde_json::to_value(AdminState::Disabled).unwrap(), json!("disabled"));
        assert_eq!(serde_json::to_value(Via::Token).unwrap(), json!("token"));
        assert_eq!(serde_json::to_value(Via::Socket).unwrap(), json!("socket"));
    }
}
