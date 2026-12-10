//! The registry on a server holding several people's vaults: devices that
//! name their person, administrators' tokens, one pairing code per person,
//! and the device-held unlock wraps.
//!
//! On a personal server every row's `user` is `None` and none of this is
//! reached: [`Registry::authenticate`] and the single pairing code behave as
//! they always have, and the personal listings never show a row that names a
//! person.
//!
//! The rule that runs through all of it is that a row says whose it is, and a
//! person only ever sees, revokes or unlocks through their own rows. An
//! administrator's token is a different kind of row altogether -- it carries
//! `Admin` and nothing else, so it can run the server and cannot open a
//! vault.

use super::{Device, DeviceInfo, PairingCode, Registry, lock, random_code};
use jatayu_core::id::UserId;
use jatayu_service::ctx::{Ctx, Scope};
use jatayu_service::error::CommandResult;
use std::sync::Arc;
use std::time::Instant;

use super::CODE_TTL;

/// Who a token belongs to: the person (`None` on a personal server), whether
/// it is an administrator's, and the call context it carries.
#[derive(Debug)]
pub struct Authenticated {
    pub user: Option<UserId>,
    pub admin: bool,
    pub ctx: Ctx,
}

impl Registry {
    /// [`Registry::authenticate`], saying whose device it is.
    ///
    /// The context's `user` is the row's; the host checks it against the
    /// person whose vault the call reaches. An administrator's token comes
    /// back with `admin` set and `Admin` as its only scope -- for the admin
    /// routes, which must refuse it anywhere else.
    pub fn authenticate_user(self: &Arc<Self>, token: &str) -> CommandResult<Authenticated> {
        self.authenticate_row(token)
    }

    /// Issue a device token for `user`, as a desk of theirs or not.
    ///
    /// Not reachable from a wire on its own: the sign-in and enrolment
    /// routes call it after they have checked a password or an invitation.
    /// The scopes that are never granted are stripped, and a list left empty
    /// is refused rather than widened -- the caller says what the device may
    /// reach (`[Scope::All]` for an ordinary sign-in).
    pub fn issue_for(
        &self,
        user: &UserId,
        name: &str,
        scopes: Vec<Scope>,
        desktop: bool,
    ) -> CommandResult<(String, String)> {
        self.issue_as(name, scopes, false, desktop, Some(*user), false)
    }

    /// Issue an administrator's token: the admin routes only.
    ///
    /// It bypasses the rule that `Admin` is never granted, because that is
    /// the one thing it is for, and in exchange it is granted nothing else
    /// and belongs to no person.
    pub fn issue_admin(&self, name: &str) -> CommandResult<(String, String)> {
        self.issue_as(name, vec![Scope::Admin], false, false, None, true)
    }

    /// The administrators' tokens, for the admin page's list of them.
    pub fn admin_tokens(&self) -> Vec<DeviceInfo> {
        let now = jiff::Timestamp::now();
        lock(&self.devices).iter().filter(|d| d.admin).map(|d| d.info(now)).collect()
    }

    /// `user`'s devices. Never another person's, never an administrator's.
    pub fn devices_for(&self, user: &UserId) -> Vec<DeviceInfo> {
        let now = jiff::Timestamp::now();
        lock(&self.devices)
            .iter()
            .filter(|d| !d.admin && d.user.as_ref() == Some(user))
            .map(|d| d.info(now))
            .collect()
    }

    /// Revoke every device of `user` (they were switched off); answers how
    /// many. Their proofs and unlock wraps go with the rows.
    pub fn revoke_user(&self, user: &UserId) -> CommandResult<usize> {
        let mut devices = lock(&self.devices);
        let doomed: Vec<String> = devices
            .iter()
            .filter(|d| !d.admin && d.user.as_ref() == Some(user))
            .map(|d| d.id.clone())
            .collect();
        if doomed.is_empty() {
            return Ok(0);
        }
        devices.retain(|d| !doomed.contains(&d.id));
        {
            let mut proofs = lock(&self.proofs);
            for id in &doomed {
                proofs.remove(id);
            }
        }
        // Inside the guard, like `revoke`: nothing may write an older
        // snapshot over this one and bring them back.
        self.save_locked(&devices)?;
        Ok(doomed.len())
    }

    /// Revoke device `id` if it is `user`'s, so one person cannot revoke
    /// another's by guessing an id. `false` when there is no such device of
    /// theirs.
    pub fn revoke_for(&self, user: &UserId, id: &str) -> CommandResult<bool> {
        let mut devices = lock(&self.devices);
        let Some(at) =
            devices.iter().position(|d| d.id == id && !d.admin && d.user.as_ref() == Some(user))
        else {
            return Ok(false);
        };
        devices.remove(at);
        lock(&self.proofs).remove(id);
        self.save_locked(&devices)?;
        Ok(true)
    }

    /// Revoke the device row a fresh sign-in replaces, if it is an ordinary
    /// device of `user`'s: never another person's, an administrator's or a
    /// token minted for an MCP client, whatever id was named -- the id comes
    /// from the client's own word, so it is only ever a hint about which of
    /// the signer's own rows is theirs. `false` when nothing was revoked.
    pub fn revoke_replaced(&self, user: &UserId, id: &str) -> CommandResult<bool> {
        let mut devices = lock(&self.devices);
        let Some(at) = devices
            .iter()
            .position(|d| d.id == id && !d.admin && !d.mcp && d.user.as_ref() == Some(user))
        else {
            return Ok(false);
        };
        devices.remove(at);
        lock(&self.proofs).remove(id);
        self.save_locked(&devices)?;
        Ok(true)
    }

    /// A pairing code for `user`, as a desk or not -- one outstanding per
    /// person.
    ///
    /// Minting another replaces the person's last, whichever of them was
    /// unspent. The failure count is deliberately left alone, unlike the
    /// personal code's: here a signed-in person asks for the code, and they
    /// must not be able to clear a stranger's lockout by doing so.
    pub fn new_pairing_code_for(&self, user: &UserId, desktop: bool) -> String {
        let code = random_code();
        let mut people = lock(&self.user_pairing);
        people.retain(|_, p| p.issued.elapsed() < CODE_TTL);
        people.insert(
            *user,
            PairingCode {
                code: code.clone(),
                issued: Instant::now(),
                desktop,
                password_free: false,
            },
        );
        code
    }

    /// Whether `user` has a pairing code outstanding.
    pub fn pairing_open_for(&self, user: &UserId) -> bool {
        lock(&self.user_pairing).get(user).is_some_and(|p| p.issued.elapsed() < CODE_TTL)
    }

    /// Keep `wrap` beside device `device_id`'s row.
    ///
    /// Only a person's own ordinary device may hold one: not an MCP token,
    /// not an administrator's, not a row naming nobody. Answers whether the
    /// row took it. The wrap is the vault's data key sealed under a key the
    /// device keeps, so on its own it opens nothing; it goes when the row
    /// goes.
    pub fn set_unlock(
        &self,
        device_id: &str,
        wrap: jatayu_core::DeviceWrap,
    ) -> CommandResult<bool> {
        let mut devices = lock(&self.devices);
        let Some(device) = devices.iter_mut().find(|d| d.id == device_id) else {
            return Ok(false);
        };
        if device.user.is_none() || device.admin || device.mcp {
            return Ok(false);
        }
        device.unlock = Some(wrap);
        self.save_locked(&devices)?;
        Ok(true)
    }

    /// Take device `device_id`'s unlock wrap away. Answers whether there was
    /// one.
    pub fn clear_unlock(&self, device_id: &str) -> CommandResult<bool> {
        let mut devices = lock(&self.devices);
        let Some(device) = devices.iter_mut().find(|d| d.id == device_id) else {
            return Ok(false);
        };
        if device.unlock.take().is_none() {
            return Ok(false);
        }
        self.save_locked(&devices)?;
        Ok(true)
    }

    /// Device `device_id`'s unlock wrap, if it has one.
    pub fn unlock_of(&self, device_id: &str) -> Option<jatayu_core::DeviceWrap> {
        lock(&self.devices).iter().find(|d| d.id == device_id).and_then(|d| d.unlock.clone())
    }

    /// A row, by id (for the routes that need more than a context).
    pub fn device(&self, device_id: &str) -> Option<Device> {
        lock(&self.devices).iter().find(|d| d.id == device_id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_service::ctx::Caller;
    use std::net::IpAddr;

    fn registry() -> (Arc<Registry>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
        (registry, dir)
    }

    fn wrap() -> jatayu_core::DeviceWrap {
        jatayu_core::DeviceWrap {
            wrapped: "00aa11bb22cc33dd44ee55ff".to_string(),
            vault_id: uuid::Uuid::now_v7(),
        }
    }

    fn ip(last: u8) -> IpAddr {
        IpAddr::from([100, 64, 0, last])
    }

    #[test]
    fn a_replaced_row_goes_only_if_it_is_the_signers_own_ordinary_device() {
        let (registry, _dir) = registry();
        let ada = UserId::new();
        let bob = UserId::new();
        let (_, mine) = registry.issue_for(&ada, "Phone", vec![Scope::All], false).unwrap();
        let (_, his) = registry.issue_for(&bob, "Phone", vec![Scope::All], false).unwrap();
        let (_, admin) = registry.issue_admin("Admin").unwrap();

        assert!(!registry.revoke_replaced(&ada, &his).unwrap(), "not another person's");
        assert!(!registry.revoke_replaced(&ada, &admin).unwrap(), "not an administrator's");
        assert!(!registry.revoke_replaced(&ada, "no-such-row").unwrap());
        assert!(registry.holds(&his) && registry.holds(&admin));

        assert!(registry.revoke_replaced(&ada, &mine).unwrap());
        assert!(!registry.holds(&mine));
    }

    #[test]
    fn a_device_is_its_persons_and_says_so_in_its_context() {
        let (registry, _dir) = registry();
        let ada = UserId::new();
        let (token, id) = registry.issue_for(&ada, "Phone", vec![Scope::All], false).unwrap();

        let authed = registry.authenticate_user(&token).unwrap();
        assert_eq!(authed.user, Some(ada));
        assert!(!authed.admin);
        assert_eq!(authed.ctx.user, Some(ada));
        assert_eq!(authed.ctx.caller, Caller::Device(id.clone()));
        assert!(authed.ctx.holds(Scope::Journals));

        // The plain door names the person too, so the service can check it.
        assert_eq!(registry.authenticate(&token).unwrap().user, Some(ada));

        let (desk, desk_id) = registry.issue_for(&ada, "Laptop", vec![Scope::All], true).unwrap();
        assert_eq!(registry.authenticate_user(&desk).unwrap().ctx.caller, Caller::Desktop(desk_id));
    }

    #[test]
    fn a_personal_row_has_no_person() {
        let (registry, _dir) = registry();
        let code = registry.new_pairing_code();
        let (token, _) = registry.pair(&code, "Laptop", vec![Scope::All]).unwrap();
        let authed = registry.authenticate_user(&token).unwrap();
        assert_eq!(authed.user, None);
        assert!(!authed.admin);
        assert_eq!(authed.ctx.user, None);
    }

    #[test]
    fn issuing_for_a_person_never_hands_out_admin_or_an_empty_list() {
        let (registry, _dir) = registry();
        let ada = UserId::new();
        let (token, _) =
            registry.issue_for(&ada, "Phone", vec![Scope::Admin, Scope::Notes], false).unwrap();
        let ctx = registry.authenticate_user(&token).unwrap().ctx;
        assert!(!ctx.holds(Scope::Admin));
        assert!(ctx.holds(Scope::Notes));
        assert!(!ctx.holds(Scope::Journals));

        assert_eq!(
            registry.issue_for(&ada, "x", vec![Scope::Admin], false).unwrap_err().code,
            "invalid"
        );
        assert_eq!(registry.issue_for(&ada, "x", vec![], false).unwrap_err().code, "invalid");
    }

    #[test]
    fn an_administrators_token_opens_no_vault_and_is_no_persons_device() {
        let (registry, _dir) = registry();
        let (token, id) = registry.issue_admin("Server admin").unwrap();

        let authed = registry.authenticate_user(&token).unwrap();
        assert!(authed.admin);
        assert_eq!(authed.user, None);
        assert_eq!(authed.ctx.scopes, vec![Scope::Admin]);
        assert!(!authed.ctx.holds(Scope::Journals), "an admin token reached a vault's data");
        assert!(!authed.ctx.holds(Scope::All));
        assert_eq!(authed.ctx.caller, Caller::Device(id.clone()));

        // The door for a vault's context refuses it outright.
        assert_eq!(registry.authenticate(&token).unwrap_err().code, "forbidden");
        // And the scope-checking door the listeners use.
        assert!(registry.authenticate_for(&token, Scope::Journals, "no").is_err());

        // On no person's list, and not the personal one either.
        assert!(registry.devices().is_empty());
        assert!(registry.devices_for(&UserId::new()).is_empty());
        // Revoking it is an ordinary revoke by id.
        assert!(registry.revoke(&id).unwrap());
        assert!(registry.authenticate_user(&token).is_err());
    }

    #[test]
    fn people_see_and_revoke_only_their_own_devices() {
        let (registry, dir) = registry();
        let (ada, bob) = (UserId::new(), UserId::new());
        let (a1, a1_id) = registry.issue_for(&ada, "Phone", vec![Scope::All], false).unwrap();
        let (a2, a2_id) = registry.issue_for(&ada, "Laptop", vec![Scope::All], true).unwrap();
        let (b1, b1_id) = registry.issue_for(&bob, "Phone", vec![Scope::All], false).unwrap();

        assert_eq!(registry.devices_for(&ada).len(), 2);
        assert_eq!(registry.devices_for(&bob).len(), 1);
        assert!(registry.devices().is_empty(), "the personal list showed a person's device");

        // Bob cannot revoke Ada's by id.
        assert!(!registry.revoke_for(&bob, &a1_id).unwrap());
        assert!(registry.authenticate_user(&a1).is_ok());
        assert!(registry.revoke_for(&ada, &a1_id).unwrap());
        assert!(registry.authenticate_user(&a1).is_err());

        // A proof for Ada's laptop, then she is switched off.
        let caller = registry.authenticate_user(&a2).unwrap().ctx.caller;
        registry.record_proof(&caller);
        assert!(!registry.proofs.lock().unwrap().is_empty());
        registry.set_unlock(&a2_id, wrap()).unwrap();

        assert_eq!(registry.revoke_user(&ada).unwrap(), 1);
        assert_eq!(registry.revoke_user(&ada).unwrap(), 0);
        assert!(registry.authenticate_user(&a2).is_err());
        assert!(registry.proofs.lock().unwrap().is_empty());
        assert!(registry.unlock_of(&a2_id).is_none(), "the wrap outlived its row");

        // Bob is untouched, in memory and on disk.
        assert_eq!(registry.authenticate_user(&b1).unwrap().user, Some(bob));
        let reopened = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
        assert!(reopened.authenticate_user(&b1).is_ok());
        assert!(reopened.authenticate_user(&a2).is_err());
        assert!(reopened.holds(&b1_id));
        assert!(!reopened.holds(&a2_id));
    }

    #[test]
    fn each_person_has_one_code_and_spending_it_names_them() {
        let (registry, _dir) = registry();
        let (ada, bob) = (UserId::new(), UserId::new());
        let first = registry.new_pairing_code_for(&ada, false);
        let bobs = registry.new_pairing_code_for(&bob, true);
        assert!(registry.pairing_open_for(&ada));
        assert!(registry.pairing_open_for(&bob));
        assert!(!registry.pairing_open(), "a person's code opened the personal one");

        // Minting again replaces: the first is dead, the second is live.
        let second = registry.new_pairing_code_for(&ada, false);
        assert_ne!(first, second);
        assert_eq!(registry.pair_user(&first, "x", vec![], None).unwrap_err().code, "bad_code");
        let (token, _, owner) = registry.pair_user(&second, "Phone", vec![], None).unwrap();
        assert_eq!(owner, Some(ada));
        assert_eq!(registry.authenticate_user(&token).unwrap().user, Some(ada));
        assert!(!registry.pairing_open_for(&ada), "a code bought two devices");

        // Bob's was minted for a desk and is still there, untouched.
        let (token, _, owner) = registry.pair_user(&bobs, "Laptop", vec![], None).unwrap();
        assert_eq!(owner, Some(bob));
        assert!(matches!(
            registry.authenticate_user(&token).unwrap().ctx.caller,
            Caller::Desktop(_)
        ));
    }

    #[test]
    fn the_personal_code_still_pairs_a_personal_device_beside_people_codes() {
        let (registry, _dir) = registry();
        let ada = UserId::new();
        registry.new_pairing_code_for(&ada, false);
        let code = registry.new_pairing_code();
        let (token, _, owner) = registry.pair_user(&code, "Laptop", vec![], None).unwrap();
        assert_eq!(owner, None);
        assert_eq!(registry.authenticate_user(&token).unwrap().user, None);
        assert!(registry.pairing_open_for(&ada));
    }

    #[test]
    fn an_expired_code_is_no_code() {
        let (registry, _dir) = registry();
        let ada = UserId::new();
        let code = registry.new_pairing_code_for(&ada, false);
        registry.user_pairing.lock().unwrap().get_mut(&ada).unwrap().issued =
            Instant::now() - CODE_TTL - std::time::Duration::from_secs(1);
        assert!(!registry.pairing_open_for(&ada));
        assert_eq!(registry.pair_user(&code, "x", vec![], None).unwrap_err().code, "bad_code");
    }

    #[test]
    fn guessing_from_one_address_does_not_shut_pairing_for_another() {
        let (registry, _dir) = registry();
        let ada = UserId::new();
        let code = registry.new_pairing_code_for(&ada, false);

        for _ in 0..super::super::PAIR_ATTEMPTS {
            assert_eq!(
                registry.pair_user("WRONGONE", "x", vec![], Some(ip(9))).unwrap_err().code,
                "bad_code"
            );
        }
        // The guesser is locked out, even with the right code...
        assert_eq!(
            registry.pair_user(&code, "x", vec![], Some(ip(9))).unwrap_err().code,
            "too_many_attempts"
        );
        // ...and the right code from elsewhere, and from nowhere in
        // particular (the global bucket), still works.
        let (_, _, owner) = registry.pair_user(&code, "Phone", vec![], Some(ip(10))).unwrap();
        assert_eq!(owner, Some(ada));
        assert_eq!(registry.pair_user("WRONGONE", "x", vec![], None).unwrap_err().code, "bad_code");
    }

    #[test]
    fn a_source_less_pairing_keeps_todays_global_throttle() {
        let (registry, _dir) = registry();
        registry.new_pairing_code();
        for _ in 0..super::super::PAIR_ATTEMPTS {
            let _ = registry.pair_user("WRONGONE", "x", vec![], None);
        }
        assert_eq!(
            registry.pair_user("WRONGONE", "x", vec![], None).unwrap_err().code,
            "too_many_attempts"
        );
        // A source-keyed attempt is not held by it.
        assert_eq!(
            registry.pair_user("WRONGONE", "x", vec![], Some(ip(1))).unwrap_err().code,
            "bad_code"
        );
    }

    #[test]
    fn a_wrap_lives_beside_its_row_and_nowhere_else() {
        let (registry, dir) = registry();
        let ada = UserId::new();
        let (token, id) = registry.issue_for(&ada, "Phone", vec![Scope::All], false).unwrap();
        let held = wrap();

        assert!(registry.unlock_of(&id).is_none());
        assert!(!registry.clear_unlock(&id).unwrap(), "nothing to clear yet");
        assert!(registry.set_unlock(&id, held.clone()).unwrap());
        assert_eq!(registry.unlock_of(&id), Some(held.clone()));
        assert_eq!(registry.device(&id).unwrap().unlock, Some(held.clone()));

        // It survives a restart...
        let path = dir.path().join("devices.json");
        let reopened = Arc::new(Registry::open(&path).unwrap());
        assert_eq!(reopened.unlock_of(&id), Some(held.clone()));
        assert!(reopened.authenticate_user(&token).is_ok());

        // ...but is in nothing a screen or a log is given.
        let listed = serde_json::to_string(&registry.devices_for(&ada)).unwrap();
        assert!(!listed.contains(&held.wrapped), "the device list showed the wrap");
        let debug = format!("{:?}", registry.device(&id).unwrap());
        assert!(!debug.contains(&held.wrapped), "a Debug print showed the wrap");
        assert!(!debug.contains(&hash_of(&token)), "a Debug print showed the token's hash");

        assert!(registry.clear_unlock(&id).unwrap());
        assert!(registry.unlock_of(&id).is_none());
        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains(&held.wrapped));

        // Revoking the row takes a wrap with it.
        registry.set_unlock(&id, held.clone()).unwrap();
        assert!(registry.revoke(&id).unwrap());
        assert!(registry.unlock_of(&id).is_none());
        assert!(!std::fs::read_to_string(&path).unwrap().contains(&held.wrapped));
    }

    fn hash_of(token: &str) -> String {
        super::super::hash(token)
    }

    #[test]
    fn only_a_persons_own_ordinary_device_may_hold_a_wrap() {
        let (registry, _dir) = registry();
        let ada = UserId::new();
        let (_, personal) = registry.issue("Personal", vec![Scope::All], false).unwrap();
        let (_, mcp) = registry.issue_for(&ada, "Phone", vec![Scope::All], false).unwrap();
        registry.devices.lock().unwrap().iter_mut().find(|d| d.id == mcp).unwrap().mcp = true;
        let (_, admin) = registry.issue_admin("Admin").unwrap();

        for id in [&personal, &mcp, &admin, &"no-such-device".to_string()] {
            assert!(!registry.set_unlock(id, wrap()).unwrap(), "{id} kept a wrap");
            assert!(registry.unlock_of(id).is_none());
        }
    }

    #[test]
    fn an_old_device_file_loads_with_every_new_field_empty_and_stays_as_it_was() {
        let old = r#"{"devices":[{"id":"a","name":"Old","tokenHash":"h","scopes":["all"],
            "created":"2026-01-01T00:00:00Z","lastSeen":"2026-01-01T00:00:00Z","mcp":false}]}"#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("devices.json");
        std::fs::write(&path, old).unwrap();
        let registry = Registry::open(&path).unwrap();
        let row = registry.device("a").unwrap();
        assert_eq!(row.user, None);
        assert!(!row.admin);
        assert!(row.unlock.is_none());

        // A personal row written back does not grow fields a personal
        // install has no use for.
        let text = serde_json::to_string(&row).unwrap();
        assert!(!text.contains("\"user\""), "{text}");
        assert!(!text.contains("\"admin\""), "{text}");
        assert!(!text.contains("\"unlock\""), "{text}");
    }

    #[tokio::test]
    async fn unlock_attempts_are_counted_per_person_and_place() {
        let (registry, _dir) = registry();
        let (ada, bob) = (UserId::new(), UserId::new());
        let caller = Caller::Device("web-peer:100.64.0.9".into());

        for _ in 0..super::super::PAIR_ATTEMPTS {
            registry.unlock_gate_for(&ada, &caller).await.unwrap().record(false);
        }
        assert_eq!(
            registry.unlock_gate_for(&ada, &caller).await.err().unwrap().code,
            "too_many_attempts"
        );
        // The same place trying Bob's vault is counted on its own.
        assert!(registry.unlock_gate_for(&bob, &caller).await.is_ok());
        // And the personal gate is a different key again.
        assert!(registry.unlock_gate(&caller).await.is_ok());
    }

    #[tokio::test]
    async fn the_attempt_counters_stay_bounded_and_keep_an_active_lockout() {
        let (registry, _dir) = registry();
        let caller = Caller::Device("web-peer:100.64.0.9".into());
        let locked = UserId::new();
        for _ in 0..super::super::PAIR_ATTEMPTS {
            registry.unlock_gate_for(&locked, &caller).await.unwrap().record(false);
        }
        // Far more made-up people than the cap, each failing once.
        for _ in 0..(super::super::MAX_UNLOCK_ENTRIES + 50) {
            registry.unlock_gate_for(&UserId::new(), &caller).await.unwrap().record(false);
        }
        assert!(registry.unlock_attempts.lock().unwrap().len() <= super::super::MAX_UNLOCK_ENTRIES);
        assert_eq!(
            registry.unlock_gate_for(&locked, &caller).await.err().unwrap().code,
            "too_many_attempts"
        );
        // A mere look at the gate leaves no entry behind, and a success clears one.
        let fresh = UserId::new();
        let before = registry.unlock_attempts.lock().unwrap().len();
        registry.unlock_gate_for(&fresh, &caller).await.unwrap();
        assert_eq!(registry.unlock_attempts.lock().unwrap().len(), before);
    }

    #[tokio::test]
    async fn one_unlock_at_a_time_by_default_and_k_with_permits() {
        use std::time::Duration;
        let user = UserId::new();
        let (a, b) = (
            Caller::Device("web-peer:100.64.0.1".into()),
            Caller::Device("web-peer:100.64.0.2".into()),
        );

        // One permit: a second guesser waits behind the first.
        let (registry, _dir) = registry();
        let held = registry.unlock_gate_for(&user, &a).await.unwrap();
        let blocked =
            tokio::time::timeout(Duration::from_millis(150), registry.unlock_gate_for(&user, &b))
                .await;
        assert!(blocked.is_err(), "two unlocks ran at once with one permit");
        drop(held);
        assert!(
            tokio::time::timeout(Duration::from_secs(2), registry.unlock_gate_for(&user, &b))
                .await
                .is_ok()
        );

        // Two permits: both proceed.
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(
            Registry::open(dir.path().join("devices.json")).unwrap().with_unlock_permits(2),
        );
        let _first = registry.unlock_gate_for(&user, &a).await.unwrap();
        let second =
            tokio::time::timeout(Duration::from_millis(500), registry.unlock_gate_for(&user, &b))
                .await;
        assert!(second.is_ok(), "the second permit was not given");
    }

    #[tokio::test]
    async fn zero_permits_still_means_one() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(
            Registry::open(dir.path().join("devices.json")).unwrap().with_unlock_permits(0),
        );
        let caller = Caller::Device("web-peer:100.64.0.1".into());
        assert!(registry.unlock_gate(&caller).await.is_ok());
    }
}
