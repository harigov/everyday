//! The plugin's build: hands tauri-build the Android library (`android/`)
//! and the Swift package (`ios/`), which the app's own build then links.
//!
//! No commands are listed. The interface never calls this plugin: the app
//! shell does, from Rust (`jatayu-app/src/phone`), through
//! [`tauri::plugin::PluginHandle::run_mobile_plugin_async`], which no access
//! list applies to. So there is nothing for a capability to grant.

const COMMANDS: &[&str] = &[];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).android_path("android").ios_path("ios").build();
}
