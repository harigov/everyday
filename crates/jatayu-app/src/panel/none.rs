//! The panel on a system with no child process to draw it: this process draws
//! the cards itself, and has nobody to tell. See [`super`] for what each
//! function is for; `linux.rs` has the same ones.

pub(super) fn is_child() -> bool {
    false
}

pub(super) fn level(_id: &str, _level: f32) {}

pub(super) fn pressed(_id: &str, _action: &str, _copied: bool, _text: Option<String>) {}

pub(super) fn held(_id: &str, _held: bool) {}

pub(super) fn theme(_theme: Option<String>) {}

pub(super) fn page_loaded() {}
