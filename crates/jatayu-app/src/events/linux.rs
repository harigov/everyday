//! Do Not Disturb on Linux: GNOME's switch. See [`super::desktop_quiet`].

pub(super) fn desktop_quiet() -> bool {
    use gtk::gio::prelude::SettingsExt;
    const SCHEMA: &str = "org.gnome.desktop.notifications";
    const KEY: &str = "show-banners";
    crate::gnome::running()
        && crate::gnome::settings(SCHEMA, &[KEY]).is_some_and(|s| !s.boolean(KEY))
}
