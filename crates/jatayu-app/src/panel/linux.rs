//! Linux's half of the panel: on Wayland the cards are drawn by the panel's
//! child process ([`super::child`]), and the app and the child tell each other
//! what they must. See [`super`] for what each function is for; `none.rs` has
//! the same ones for a system with no child.

use super::child;

/// Whether this process is the panel's child, which only draws.
pub(super) fn is_child() -> bool {
    child::is_child()
}

/// A card's level, to the child.
pub(super) fn level(id: &str, level: f32) {
    child::level(id, level);
}

/// A press in the child goes up the pipe, to the app.
pub(super) fn pressed(id: &str, action: &str, copied: bool, text: Option<String>) {
    child::pressed(id, action, copied, text);
}

/// A hold in the child goes up the pipe, to the app that keeps the clocks.
pub(super) fn held(id: &str, held: bool) {
    child::held(id, held);
}

/// The theme, to the child.
pub(super) fn theme(theme: Option<String>) {
    child::theme(theme);
}

/// The child's page is up and listening.
pub(super) fn page_loaded() {
    child::page_loaded();
}
