//! Do Not Disturb on a Mac: there is no public way to ask whether a Focus
//! is on, so the answer is no. See [`super::desktop_quiet`].

pub(super) fn desktop_quiet() -> bool {
    false
}
