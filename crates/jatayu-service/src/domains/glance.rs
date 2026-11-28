//! The top bar's counts -- see [`crate::glance`].
//!
//! Scoped `All`, as `karma` is: one answer reads tasks, mail, the calendar and
//! goals, so a client granted only one of those would learn the others
//! through it.

use crate::command;
use crate::ctx::Ctx;
use crate::error::CommandResult;
use crate::glance::{Glance, GlanceStat};
use crate::service::Service;
use jiff::civil::Date;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlanceArgs {
    pub stats: Vec<GlanceStat>,
    #[serde(default)]
    pub week_start: Option<Date>,
}

async fn glance(svc: Arc<Service>, _ctx: Ctx, args: GlanceArgs) -> CommandResult<Glance> {
    crate::glance::glance(&svc, args.stats, args.week_start).await
}

pub static COMMANDS: &[crate::command::Command] = &[command! {
    name: "glance", scope: All, effect: Read,
    args: GlanceArgs, returns: "Glance",
    signature: &[("stats", "GlanceStat[]", true), ("weekStart", "string | null", false)],
    run: glance,
}];
