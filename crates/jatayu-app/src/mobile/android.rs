//! The phone shell on Android.

use tauri::WebviewWindow;

/// What a freshly built window needs on Android: the context cpal asks for.
pub fn window_built(window: &WebviewWindow) {
    android_context(window);
}

/// Hand `ndk-context` the Java VM and the application's Context, once.
///
/// cpal's AAudio backend asks it for them to find the microphone and the
/// speaker, and panics when nobody has said -- "android context was not
/// initialized" -- which took talking to the assistant down with it. Tauri
/// drives Android through its own JNI glue and never says, so this does, as
/// soon as the window's webview exists. The application's Context rather
/// than the activity's: it outlives any one activity, and the reference is
/// held for the life of the process.
fn android_context(window: &tauri::WebviewWindow) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let set = window.with_webview(|webview| {
        webview.jni_handle().exec(|env, activity, _webview| {
            ONCE.call_once(|| {
                let context = env
                    .call_method(
                        activity,
                        "getApplicationContext",
                        "()Landroid/content/Context;",
                        &[],
                    )
                    .and_then(|value| value.l());
                let (Ok(vm), Ok(context)) = (env.get_java_vm(), context) else {
                    tracing::warn!("audio: the Android context could not be found");
                    return;
                };
                let Ok(context) = env.new_global_ref(context) else { return };
                // SAFETY: the VM pointer is this process's own, and a global
                // reference is valid on every thread; it is never released
                // (forgotten below), so what ndk-context hands out outlives
                // every use of it.
                unsafe {
                    ndk_context::initialize_android_context(
                        vm.get_java_vm_pointer().cast(),
                        context.as_obj().as_raw().cast(),
                    );
                }
                std::mem::forget(context);
            });
        });
    });
    if let Err(e) = set {
        tracing::warn!(error = %e, "audio: the webview was not there to find the Android context through");
    }
}

/// Where this process's log goes on Android: logcat, under the tag
/// `Jatayu`. An app's standard output goes nowhere there, so without this
/// `adb logcat` would show nothing of ours.
pub struct Logcat;

mod logcat {
    use std::ffi::{CString, c_char, c_int};
    use tracing::{Level, Metadata};
    use tracing_subscriber::fmt::MakeWriter;

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    /// One event's line, written to logcat when the formatter is done with
    /// it.
    pub struct Line {
        priority: c_int,
        bytes: Vec<u8>,
    }

    impl std::io::Write for Line {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Drop for Line {
        fn drop(&mut self) {
            let text = String::from_utf8_lossy(&self.bytes);
            let text = text.trim_end().replace('\0', " ");
            if text.is_empty() {
                return;
            }
            let Ok(text) = CString::new(text) else { return };
            // SAFETY: both are NUL-terminated strings that outlive the call,
            // which copies them.
            unsafe {
                __android_log_write(self.priority, c"Jatayu".as_ptr(), text.as_ptr());
            }
        }
    }

    /// Android's own priorities: `android/log.h`.
    fn priority(level: &Level) -> c_int {
        match *level {
            Level::ERROR => 6,
            Level::WARN => 5,
            Level::INFO => 4,
            Level::DEBUG => 3,
            Level::TRACE => 2,
        }
    }

    impl<'a> MakeWriter<'a> for super::Logcat {
        type Writer = Line;

        fn make_writer(&'a self) -> Line {
            Line { priority: priority(&Level::INFO), bytes: Vec::new() }
        }

        fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Line {
            Line { priority: priority(meta.level()), bytes: Vec::new() }
        }
    }
}
