//! The registry on a server holding several people's vaults: devices that
//! name their person, administrators' tokens, one pairing code per person,
//! and the device-held unlock wraps.
//!
//! On a personal server every row's `user` is `None` and none of this is
//! reached.
//!
//! CONTRACT STUB (multi-user, wave 2): the registry owner writes these.

use super::{Device, DeviceInfo, Registry};
use jatayu_core::id::UserId;
use jatayu_service::ctx::Ctx;
use jatayu_service::error::{CommandError, CommandResult, codes};

fn not_yet() -> CommandError {
    CommandError::new(codes::UNSUPPORTED, "several people on one server is not built yet")
}

/// Who a token belongs to: the person (`None` on a personal server), whether
/// it is an administrator's, and the call context it carries.
pub struct Authenticated {
    pub user: Option<UserId>,
    pub admin: bool,
    pub ctx: Ctx,
}

impl Registry {
    /// [`Registry::authenticate`], saying whose device it is.
    pub fn authenticate_user(&self, token: &str) -> CommandResult<Authenticated> {
        let _ = token;
        Err(not_yet())
    }

    /// Issue a device token for `user`.
    pub fn issue_for(
        &self,
        user: &UserId,
        name: &str,
        scopes: Vec<jatayu_service::ctx::Scope>,
        desktop: bool,
    ) -> CommandResult<(String, String)> {
        let _ = (user, name, scopes, desktop);
        Err(not_yet())
    }

    /// Issue an administrator's token: the admin routes only.
    pub fn issue_admin(&self, name: &str) -> CommandResult<(String, String)> {
        let _ = name;
        Err(not_yet())
    }

    /// `user`'s devices.
    pub fn devices_for(&self, user: &UserId) -> Vec<DeviceInfo> {
        let _ = user;
        Vec::new()
    }

    /// Revoke every device of `user` (they were switched off); answers how
    /// many.
    pub fn revoke_user(&self, user: &UserId) -> CommandResult<usize> {
        let _ = user;
        Err(not_yet())
    }

    /// A pairing code for `user`, as a desk or not -- one outstanding per
    /// person.
    pub fn new_pairing_code_for(&self, user: &UserId, desktop: bool) -> String {
        let _ = (user, desktop);
        String::new()
    }

    /// Keep `wrap` beside device `device_id`'s row.
    pub fn set_unlock(
        &self,
        device_id: &str,
        wrap: jatayu_core::DeviceWrap,
    ) -> CommandResult<bool> {
        let _ = (device_id, wrap);
        Err(not_yet())
    }

    /// Take device `device_id`'s unlock wrap away.
    pub fn clear_unlock(&self, device_id: &str) -> CommandResult<bool> {
        let _ = device_id;
        Err(not_yet())
    }

    /// Device `device_id`'s unlock wrap, if it has one.
    pub fn unlock_of(&self, device_id: &str) -> Option<jatayu_core::DeviceWrap> {
        let _ = device_id;
        None
    }

    /// A row, by id (for the routes that need more than a context).
    pub fn device(&self, device_id: &str) -> Option<Device> {
        let _ = device_id;
        None
    }
}
