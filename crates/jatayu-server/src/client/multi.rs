//! Signing in to a server holding several people's vaults, joining one, and
//! letting this device unlock the vault after the server restarts.
//!
//! Signing in and joining do what pairing does, in the same order and for the
//! same reason: the certificate is fetched and compared with the fingerprint
//! in the link the person carried, a client that trusts that certificate and
//! no other is built, and only then does the password -- or the invitation
//! code -- leave this machine. See [`RemoteClient::pair`].

use super::{
    Connection, ErrorForBody, RemoteClient, check_protocol, client_for, fetch_certificate,
    hello_with, transport,
};
use crate::pairing::Invite;
use crate::wake::ChannelOutcome;
use crate::wire::{
    ContactView, EnrollRequest, Enrolled, Hello, LoginRequest, Paired, SetContact, path,
    protocol_headers,
};
use jatayu_core::VaultStatus;
use jatayu_service::Ctx;
use jatayu_service::error::{CommandError, CommandResult};
use serde_json::json;

/// What a call about the person's own contact answered, as a view.
fn contact_view(answer: serde_json::Value) -> CommandResult<ContactView> {
    serde_json::from_value(answer)
        .map_err(|e| CommandError::new("network", format!("that computer's answer: {e}")))
}

/// What reaching a server and checking who it is leaves in hand, before
/// anything secret is sent.
struct Reached {
    http: reqwest::Client,
    base: String,
    cert_pem: String,
    pinned: bool,
    hello: Hello,
}

/// Fetch the certificate `invite` names and pin it, or -- for a link with
/// no fingerprint -- leave the server to the ordinary check; then ask it who
/// it is and refuse one that does not hold several people.
///
/// The three steps of [`RemoteClient::pair`], in its order: nothing is sent
/// to a server whose certificate is not the one that was carried over.
async fn reach(invite: &Invite) -> CommandResult<Reached> {
    let pinned = !invite.fingerprint.is_empty();
    let cert_pem = if pinned {
        let cert_pem = fetch_certificate(&invite.host).await?;
        let der = crate::tls::pem_to_der(&cert_pem)?;
        let seen = crate::tls::fingerprint_of(&der);
        if !seen.eq_ignore_ascii_case(&invite.fingerprint) {
            return Err(CommandError::new(
                "fingerprint",
                "that computer answered with a different certificate from the one in the \
                 link. Either the link is old, or something is between you and it.",
            ));
        }
        cert_pem
    } else {
        String::new()
    };

    let http = client_for(&cert_pem)?;
    let base = format!("https://{}", invite.host);
    let hello = hello_with(&http, &base).await.map_err(|e| {
        if pinned {
            e
        } else {
            CommandError::new(
                &e.code,
                format!(
                    "{} This link has no certificate fingerprint in it, so that computer has to \
                     show a certificate a public authority issued. If it serves its own, copy a \
                     fresh link from it.",
                    e.message
                ),
            )
        }
    })?;
    check_protocol(hello.protocol)?;
    if !hello.multi_user {
        return Err(CommandError::new(
            "invalid",
            "that computer holds one person's vault and is joined with a pairing code, not a \
             name and password.",
        ));
    }
    Ok(Reached { http, base, cert_pem, pinned, hello })
}

impl Reached {
    /// The connection to keep for `paired`, on this server.
    fn connection(&self, invite: &Invite, paired: &Paired, user: &str) -> Connection {
        Connection {
            id: paired.device_id.clone(),
            name: if self.hello.name.is_empty() {
                invite.name.clone()
            } else {
                self.hello.name.clone()
            },
            host: invite.host.clone(),
            // What the server says of itself is only worth recording when it
            // is what was pinned.
            fingerprint: if self.pinned { self.hello.fingerprint.clone() } else { String::new() },
            cert_pem: self.cert_pem.clone(),
            paired: jiff::Timestamp::now(),
            // The server's word for who this is, falling back to what was
            // typed (a server that did not say).
            user: paired.user.clone().unwrap_or_else(|| user.to_string()),
        }
    }
}

impl RemoteClient {
    /// Sign in to the server `invite` names (a link with no code) as `user`,
    /// pinning its certificate as pairing does, and get this device a token.
    /// `replaces` is this device's previous device id there, if it has one,
    /// for the server to revoke.
    /// Answers the client and the token to keep.
    pub async fn login(
        invite: &Invite,
        user: &str,
        password: &str,
        device_name: &str,
        desktop: bool,
        replaces: Option<String>,
    ) -> CommandResult<(Self, String)> {
        let reached = reach(invite).await?;
        let request = LoginRequest {
            user: user.trim().to_lowercase(),
            password: password.to_string(),
            device_name: device_name.to_string(),
            desktop,
            replaces,
        };
        let paired: Paired =
            protocol_headers(reached.http.post(format!("{}{}", reached.base, path::LOGIN)))
                .json(&request)
                .send()
                .await
                .map_err(transport)?
                .error_for_body()
                .await?
                .json()
                .await
                .map_err(transport)?;
        let connection = reached.connection(invite, &paired, &request.user);
        let token = paired.token.clone();
        Ok((Self::new(reached.http, reached.base, paired.token, connection), token))
    }

    /// Join the server `invite` names with its invitation `code`, choosing
    /// `password`. Answers the client, the token to keep, and the recovery
    /// code to show once.
    pub async fn enroll(
        invite: &Invite,
        code: &str,
        password: &str,
        device_name: &str,
        desktop: bool,
        timezone: Option<&str>,
    ) -> CommandResult<(Self, String, String)> {
        let reached = reach(invite).await?;
        let request = EnrollRequest {
            code: code.trim().to_string(),
            password: password.to_string(),
            device_name: device_name.to_string(),
            desktop,
            timezone: timezone.map(str::to_string),
        };
        let enrolled: Enrolled =
            protocol_headers(reached.http.post(format!("{}{}", reached.base, path::ENROLL)))
                .json(&request)
                .send()
                .await
                .map_err(transport)?
                .error_for_body()
                .await?
                .json()
                .await
                .map_err(transport)?;
        let connection = reached.connection(invite, &enrolled.paired, "");
        let token = enrolled.paired.token.clone();
        let client = Self::new(reached.http, reached.base, enrolled.paired.token, connection);
        Ok((client, token, enrolled.recovery_code))
    }

    /// What the server says of itself, whole.
    pub async fn hello(&self) -> CommandResult<Hello> {
        hello_with(&self.http, &self.base).await
    }

    /// Let this device unlock the vault after a restart: send `device_key`
    /// (this device's own half, hex) with the password; the server keeps the
    /// vault's key wrapped under it.
    pub async fn enable_device_unlock(
        &self,
        ctx: &Ctx,
        password: &str,
        device_key: &str,
    ) -> CommandResult<()> {
        self.call(
            ctx,
            "enable_device_unlock",
            json!({ "password": password, "deviceKey": device_key }),
        )
        .await
        .map(|_| ())
    }

    /// Unlock the vault with this device's half of the key.
    pub async fn unlock_device(&self, ctx: &Ctx, device_key: &str) -> CommandResult<VaultStatus> {
        let answer = self.call(ctx, "unlock_device", json!({ "deviceKey": device_key })).await?;
        serde_json::from_value(answer)
            .map_err(|e| CommandError::new("network", format!("that computer's answer: {e}")))
    }

    /// Stop this device unlocking the vault: the server drops its half.
    pub async fn disable_device_unlock(&self, ctx: &Ctx) -> CommandResult<()> {
        self.call(ctx, "disable_device_unlock", json!({})).await.map(|_| ())
    }

    /// How the server reaches this person while their vault is locked, and
    /// what the administrator has switched on.
    pub async fn wake_contact(&self, ctx: &Ctx) -> CommandResult<ContactView> {
        contact_view(self.call(ctx, "get_wake_contact", json!({})).await?)
    }

    /// Change how the server reaches this person; answers the new contact.
    pub async fn set_wake_contact(&self, ctx: &Ctx, set: SetContact) -> CommandResult<ContactView> {
        let args = serde_json::to_value(set)
            .map_err(|e| CommandError::new("invalid", format!("set_wake_contact: {e}")))?;
        contact_view(self.call(ctx, "set_wake_contact", args).await?)
    }

    /// Make a new topic and drop the old one; answers the new contact.
    pub async fn rotate_wake_topic(&self, ctx: &Ctx) -> CommandResult<ContactView> {
        contact_view(self.call(ctx, "rotate_wake_topic", json!({})).await?)
    }

    /// Send a test notice now, and say how each way of reaching them did.
    pub async fn test_wake_contact(&self, ctx: &Ctx) -> CommandResult<Vec<ChannelOutcome>> {
        let answer = self.call(ctx, "test_wake_contact", json!({})).await?;
        serde_json::from_value(answer.get("outcomes").cloned().unwrap_or_else(|| json!([])))
            .map_err(|e| CommandError::new("network", format!("that computer's answer: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invite() -> Invite {
        Invite {
            host: "box.example:7397".into(),
            fingerprint: "ab".into(),
            code: String::new(),
            name: "Home".into(),
            user: String::new(),
        }
    }

    fn reached(name: &str, pinned: bool) -> Reached {
        Reached {
            http: reqwest::Client::new(),
            base: "https://box.example:7397".into(),
            cert_pem: if pinned { "PEM".into() } else { String::new() },
            pinned,
            hello: Hello {
                name: name.into(),
                protocol: jatayu_service::PROTOCOL,
                fingerprint: "ab".into(),
                locked: true,
                pairing: false,
                multi_user: true,
            },
        }
    }

    fn paired(user: Option<&str>) -> Paired {
        Paired {
            token: "t".into(),
            device_id: "d1".into(),
            protocol: jatayu_service::PROTOCOL,
            user: user.map(str::to_string),
        }
    }

    #[test]
    fn the_connection_names_the_person_the_server_says_it_is() {
        let c = reached("Family", true).connection(&invite(), &paired(Some("asha")), "typed");
        assert_eq!(c.user, "asha");
        assert_eq!(c.id, "d1");
        assert_eq!(c.name, "Family");
        assert_eq!(c.host, "box.example:7397");
        assert_eq!(c.fingerprint, "ab");
        assert_eq!(c.cert_pem, "PEM");
    }

    #[test]
    fn a_server_that_did_not_say_is_taken_at_what_was_typed() {
        let c = reached("Family", true).connection(&invite(), &paired(None), "asha");
        assert_eq!(c.user, "asha");
    }

    #[test]
    fn an_unnamed_server_is_called_what_the_link_called_it_and_an_unpinned_one_pins_nothing() {
        let c = reached("", false).connection(&invite(), &paired(Some("asha")), "asha");
        assert_eq!(c.name, "Home");
        assert_eq!(c.fingerprint, "");
        assert_eq!(c.cert_pem, "");
    }
}
