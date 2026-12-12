//! Android's words.

use jatayu_phone::Permission;

pub const NAME: &str = "android";
pub const CONNECTOR: &str = "healthConnect";
pub const USAGE_PERMISSION: Permission = Permission::UsageAccess;
pub const USAGE_UNAVAILABLE: &str = "This phone cannot share its app usage";
pub const USAGE_NOT_ALLOWED: &str =
    "Usage access is off for Jatayu. Turn it on in the phone's settings";
pub const GUARD_UNAVAILABLE: &str = "This phone cannot run the focus guard";
pub const HEALTH_UNAVAILABLE: &str = "Health Connect is not available on this phone";
pub const HEALTH_NOT_ALLOWED: &str =
    "Jatayu is not allowed to read Health Connect's data. Allow it in Health Connect";
