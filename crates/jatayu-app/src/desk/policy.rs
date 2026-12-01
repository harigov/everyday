//! What the assistant may ask of this desktop, in one place.
//!
//! The desk is the assistant acting on a person's own computer: what it is
//! asked to do comes from a model that reads strangers' mail and web pages,
//! and over the desk link from another computer altogether. So the rule is
//! not left to each call: [`DeskPolicy::allows`] says yes or no to a
//! [`DeskCall`], and the desk applies it to the same calls whether they come
//! from a turn at this computer or are lent to a server (`jatayu_server::client`
//! reaches [`AppDesk`](super::AppDesk), which asks here first).
//!
//! The rules, each a thing a hostile page could otherwise have made the
//! assistant do:
//!
//! - **Launch** only what this desktop lists as an installed application.
//!   Never a path, a command line or a desktop file the model made up.
//! - **Open** only `http` and `https` addresses, with no control characters,
//!   and files by id (they are the files catalog's, which is the files folder;
//!   see `crate::files` for what is refused even from there).
//! - **Type** and **read the selection** only while a talk session started on
//!   this desktop is live: typing is the person's own keyboard.
//! - **Copy** is allowed: it only puts words on the clipboard, and the portal
//!   asks on Wayland.

use jatayu_server::desk::DeskCall;

/// The facts the rules depend on, taken when a call arrives: a talk
/// session comes and goes, and the installed applications change.
pub struct DeskPolicy<'a> {
    /// The ids of the applications this desktop lists as installed
    /// (`Desk::apps`). Empty where it lists none, which allows no launch.
    pub apps: &'a [String],
    /// Whether a talk session this desktop started is live now.
    pub typing_live: bool,
}

impl DeskPolicy<'_> {
    /// Whether `call` may be made. The error is a refusal in words for the
    /// person, which the model reads and passes on.
    pub fn allows(&self, call: &DeskCall) -> Result<(), &'static str> {
        match call {
            DeskCall::OpenUrl { url } => {
                if is_web_address(url) {
                    Ok(())
                } else {
                    Err("Only web addresses can be opened.")
                }
            }
            DeskCall::Launch { id } => {
                if self.lists(id) {
                    Ok(())
                } else {
                    Err("That application isn't installed.")
                }
            }
            DeskCall::TypeText { .. } | DeskCall::SelectedText => {
                if self.typing_live {
                    Ok(())
                } else {
                    Err("Nothing on your computer can type just now.")
                }
            }
            // By id into the files catalog; what a file may be opened as is
            // `crate::files`'s to refuse.
            DeskCall::OpenFile { .. }
            | DeskCall::ShowSection { .. }
            | DeskCall::Apps
            | DeskCall::Media { .. }
            | DeskCall::Volume { .. }
            | DeskCall::Setting { .. }
            | DeskCall::LockScreen
            | DeskCall::Copy { .. } => Ok(()),
        }
    }

    /// Whether `id` is one of the listed applications. An id left without its
    /// `.desktop` is the same application (the launcher accepts it), but it
    /// is still only ever one of the listed ones, compared whole: no prefix, no
    /// path, no case folding.
    fn lists(&self, id: &str) -> bool {
        let id = id.trim();
        !id.is_empty()
            && self
                .apps
                .iter()
                .any(|app| app == id || app.strip_suffix(".desktop").is_some_and(|bare| bare == id))
    }
}

/// Is `url` something the browser should be given: a web address, and
/// nothing a desktop would take for a command? Only `http` and `https`, as a
/// scheme and not as the start of something else, and no control characters
/// -- a newline in an address is how one argument becomes two to a program
/// that is handed it.
fn is_web_address(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty()) && !url.chars().any(|c| c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::id::FileId;

    fn call_launch(id: &str) -> DeskCall {
        DeskCall::Launch { id: id.to_string() }
    }

    #[test]
    fn only_listed_applications_are_launched() {
        let apps = vec!["org.gnome.Nautilus.desktop".to_string(), "firefox.desktop".to_string()];
        let policy = DeskPolicy { apps: &apps, typing_live: false };
        assert!(policy.allows(&call_launch("org.gnome.Nautilus.desktop")).is_ok());
        assert!(policy.allows(&call_launch("firefox")).is_ok());
        for refused in [
            "",
            "  ",
            "/tmp/evil.desktop",
            "../../tmp/evil.desktop",
            "firefox.desktop --new-window",
            "FIREFOX",
            "fire",
            "bash",
        ] {
            assert!(policy.allows(&call_launch(refused)).is_err(), "{refused:?}");
        }
        let none = DeskPolicy { apps: &[], typing_live: false };
        assert!(none.allows(&call_launch("firefox")).is_err());
    }

    #[test]
    fn typing_needs_a_live_talk_session() {
        let text = DeskCall::TypeText { text: "hi".into() };
        let quiet = DeskPolicy { apps: &[], typing_live: false };
        assert!(quiet.allows(&text).is_err());
        assert!(quiet.allows(&DeskCall::SelectedText).is_err());
        let talking = DeskPolicy { apps: &[], typing_live: true };
        assert!(talking.allows(&text).is_ok());
        assert!(talking.allows(&DeskCall::SelectedText).is_ok());
    }

    #[test]
    fn links_are_web_addresses_and_the_rest_is_allowed() {
        let policy = DeskPolicy { apps: &[], typing_live: false };
        let open = |url: &str| DeskCall::OpenUrl { url: url.to_string() };
        assert!(policy.allows(&open("https://example.com/a?b=c")).is_ok());
        assert!(policy.allows(&open("HTTP://example.com")).is_ok());
        for refused in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "example.com",
            "https://example.com\n--help",
            "smb://host/share",
        ] {
            assert!(policy.allows(&open(refused)).is_err(), "{refused:?}");
        }
        assert!(policy.allows(&DeskCall::Copy { text: "x".into() }).is_ok());
        assert!(policy.allows(&DeskCall::OpenFile { id: FileId::new() }).is_ok());
    }
}
