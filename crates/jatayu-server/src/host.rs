//! A server holding several people's vaults: one `Service` per person behind
//! one router.
//!
//! Each person is a [`UserRuntime`] -- their service, their event stream,
//! their web sessions and pairing code -- held by the [`Host`], which every
//! route asks for the runtime of whoever the request authenticated as
//! ([`Authed`]). A personal server is a host with exactly one runtime, built
//! by the constructors that always built a server, so nothing about it
//! changes.
//!
//! What a host needs from outside this crate -- the directory of people,
//! making a vault for somebody joining, opening and bringing up a person's
//! service -- is the [`UserBackend`] the command line provides.
//!
//! CONTRACT STUB (multi-user, wave 2): the host owner writes it.

use crate::sse::Broadcaster;
use jatayu_core::id::UserId;
use jatayu_service::error::CommandResult;
use jatayu_service::{Ctx, Service};
use std::sync::Arc;

/// One person on the server: their service and everything per-person the
/// router keeps for them.
pub struct UserRuntime {
    pub id: UserId,
    /// What they sign in as (`""` on a personal server).
    pub handle: String,
    pub service: Arc<Service>,
    /// Their `/v1/events` and `/web/events`: never a channel shared with
    /// anybody else.
    pub broadcaster: Arc<Broadcaster>,
}

/// A request that authenticated as somebody: who, the call's context, and
/// their runtime.
pub struct Authed {
    pub user: Option<UserId>,
    pub ctx: Ctx,
    pub rt: Arc<UserRuntime>,
}

/// One person in the directory, as the host needs them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserEntry {
    pub id: UserId,
    pub handle: String,
    pub active: bool,
    pub is_admin: bool,
}

/// What a host needs from outside this crate. See the module docs.
pub trait UserBackend: Send + Sync + 'static {
    /// The person who signs in as `handle`.
    fn by_handle(&self, handle: &str) -> Option<UserEntry>;
    /// The person `id`.
    fn by_id(&self, id: &UserId) -> Option<UserEntry>;
    /// Everybody.
    fn list(&self) -> Vec<UserEntry>;
    /// Somebody joining with `code`: make their vault under `password` and
    /// answer who they are and their recovery code.
    fn enroll(
        &self,
        code: &str,
        password: &str,
        timezone: Option<&str>,
    ) -> futures::future::BoxFuture<'static, CommandResult<(UserId, String)>>;
    /// `user`'s runtime: opened and brought up the first time it is asked
    /// for, then kept.
    fn runtime(
        &self,
        user: &UserId,
    ) -> futures::future::BoxFuture<'static, CommandResult<Arc<UserRuntime>>>;
}

/// See the module docs.
pub struct Host {
    pub name: String,
}
