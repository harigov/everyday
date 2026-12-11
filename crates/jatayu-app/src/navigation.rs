//! Where this application's own windows may navigate to.
//!
//! A window that loads the interface never has a reason to leave it. The
//! interface is one document, every link that goes out to the web is meant
//! for the system browser (`ui/src/lib/open-external.ts`), and a message,
//! story or invitation is drawn inside a sandboxed `srcdoc` frame that
//! cannot navigate anything but itself. So a top-level navigation anywhere
//! else is either a link that forgot to go through `openExternal` or
//! somebody else's address doing the steering -- a subscribed calendar's
//! event URL, say -- and neither should replace the window.
//!
//! It matters more than a lost page would suggest, because Tauri decides
//! who may call the shell's commands by the *document's* origin: the app's
//! own and every custom scheme it registers (`jatayu:`) count as local
//! and get the main window's full IPC. A stranger's page in the main window
//! is a frameless phishing screen with no address bar and no way back; one
//! of the vault's own blobs loaded as a document would be running with the
//! application's own authority. `protocol.rs` sends every `jatayu:`
//! response with a `sandbox` content security policy for the second case;
//! this is the wall in front of both.
//!
//! What stays allowed is exactly what the interface does on its own:
//!
//! * its own origin -- `tauri://localhost`, or `http(s)://tauri.localhost`
//!   where Tauri maps custom schemes onto `http` (Windows, Android) --
//!   and, under `tauri dev`, the dev server's;
//! * `about:` -- `about:srcdoc` is how every sandboxed body frame loads,
//!   and WebKit asks about subframes too;
//! * `blob:` -- an export or an OPML file handed to the person through a
//!   `<a download>` on an object URL the interface made itself;
//! * `jatayu:` -- a file attached to a note is a plain `<a>` to its blob,
//!   which opens or downloads it. That response carries the `sandbox` policy,
//!   so whatever the bytes are, nothing in them runs.
//!
//! Anything else is refused and logged. Nothing is opened in its place: a
//! navigation can come from a frame or a script rather than a click, and
//! opening the system browser on a stranger's say-so would only move the
//! problem.

//!
//! A link that asks for a window of its own is the other way out, and the only
//! one that goes anywhere: every link in a message or a story has
//! `target="_blank"` (`sanitize.rs` puts it there, and the frame's `<base>` says
//! the same). WebKitGTK answers one by asking the application for a new view,
//! and an application with nothing to say about that gets no window, no
//! navigation and no error, so the link is simply dead. WebKit on a Mac puts the
//! request to the navigation policy first, which wry as published hands to
//! [`guard`] -- which refuses it, so the window was never asked for. The wry in
//! `vendor/wry` lets a request with no target frame through to the UI delegate
//! instead, as WebKitGTK does. [`new_window`] hands
//! the web's addresses to the system browser, and refuses the rest. That is safe
//! to do where the top-level case above is not, because such a request can only
//! come from a click: the frames it can come from have no script to fake one
//! with, and the sandbox's `allow-popups` lets nothing else ask.

use tauri::Url;
use tauri::webview::NewWindowResponse;
use tauri_plugin_opener::OpenerExt;

/// The guard both windows are built with. `dev` is the dev server's address
/// when this is a `tauri dev` build, and `None` otherwise.
pub fn guard(dev: Option<Url>) -> impl Fn(&Url) -> bool + Send + 'static {
    move |url| {
        let ok = allowed(url, dev.as_ref());
        if !ok {
            tracing::warn!(%url, "refused to navigate an application window away from the interface");
        }
        ok
    }
}

/// The dev server's address, when this build loads the interface from one.
pub fn dev_url<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<Url> {
    if tauri::is_dev() { app.config().build.dev_url.clone() } else { None }
}

/// What a window does when something in it asks for another. No window is ever
/// made: see the module docs.
pub fn new_window<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> impl Fn(Url, tauri::webview::NewWindowFeatures) -> NewWindowResponse<R> + Send + 'static {
    move |url, _| {
        if opens_in_browser(&url) {
            if let Err(e) = app.opener().open_url(url.as_str(), None::<&str>) {
                tracing::warn!(error = %e, "could not hand a link to the system browser");
            }
        } else {
            tracing::warn!(%url, "refused a link that is not a web address");
        }
        NewWindowResponse::Deny
    }
}

fn opens_in_browser(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && !url.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("tauri.localhost")
                || host.eq_ignore_ascii_case("jatayu.localhost")
        })
}

fn allowed(url: &Url, dev: Option<&Url>) -> bool {
    match url.scheme() {
        "tauri" | "about" | "blob" | "jatayu" => true,
        "http" | "https" => {
            let host = url.host_str().unwrap_or_default();
            if host.eq_ignore_ascii_case("tauri.localhost")
                || host.eq_ignore_ascii_case("jatayu.localhost")
            {
                return true;
            }
            dev.is_some_and(|dev| same_origin(url, dev))
        }
        _ => false,
    }
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).expect("a test URL is well formed")
    }

    #[test]
    fn the_interface_and_its_own_frames_and_downloads_stay_allowed() {
        for ok in [
            "tauri://localhost/",
            "tauri://localhost/writing.html",
            "http://tauri.localhost/index.html",
            "https://tauri.localhost/",
            "about:srcdoc",
            "about:blank",
            "blob:tauri://localhost/5e1b0c4a-8d0e-4b8e-9d61-0c4b3c1f2a77",
            "jatayu://localhost/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "http://jatayu.localhost/0123456789abcdef",
        ] {
            assert!(allowed(&url(ok), None), "{ok} should be allowed");
        }
    }

    #[test]
    fn only_the_web_goes_to_the_system_browser() {
        for yes in ["https://example.com/a?b=1", "http://example.com/"] {
            assert!(opens_in_browser(&url(yes)), "{yes} should open");
        }
        for no in [
            "jatayu://mail/part/m/0",
            "http://jatayu.localhost/mail/part/m/0",
            "https://tauri.localhost/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "mailto:someone@example.com",
            "about:blank",
        ] {
            assert!(!opens_in_browser(&url(no)), "{no} should not");
        }
    }

    #[test]
    fn the_web_and_other_schemes_are_refused() {
        for bad in [
            "https://evil.example/",
            "http://localhost:5273/",
            "https://tauri.localhost.evil.example/",
            "file:///etc/passwd",
            "data:text/html,<script>alert(1)</script>",
            "javascript:alert(1)",
            "mailto:someone@example.com",
        ] {
            assert!(!allowed(&url(bad), None), "{bad} should be refused");
        }
    }

    /// On a Mac, a link's request for a new window reaches [`new_window`] only
    /// through the patched wry in `vendor/wry` (see its CHANGELOG): the one
    /// published puts it to [`guard`] first, which refuses it, and every link in
    /// a mail is dead. A wry from the registry in `Cargo.lock` means Tauri has
    /// moved on and the patch is no longer applied -- carry it forward, or drop
    /// it if upstream now tells a new window from a navigation.
    #[test]
    fn the_wry_in_use_is_the_one_patched_for_links_on_a_mac() {
        let lock =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"))
                .expect("the workspace has a Cargo.lock");
        let wry: Vec<&str> = lock
            .split("[[package]]")
            .filter(|package| package.contains("\nname = \"wry\"\n"))
            .collect();
        assert_eq!(wry.len(), 1, "one wry in the lock");
        assert!(
            !wry[0].contains("\nsource = "),
            "wry comes from the registry, not vendor/wry: the macOS link patch is not applied"
        );
    }

    #[test]
    fn the_dev_server_is_allowed_only_when_this_build_uses_one() {
        let dev = url("http://localhost:5273");
        assert!(allowed(&url("http://localhost:5273/index.html"), Some(&dev)));
        assert!(!allowed(&url("http://localhost:5274/"), Some(&dev)));
        assert!(!allowed(&url("https://localhost:5273/"), Some(&dev)));
        assert!(!allowed(&url("http://localhost:5273/"), None));
    }
}
