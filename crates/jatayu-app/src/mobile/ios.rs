//! The phone shell on an iPhone.

/// Let the page run from edge to edge on an iPhone, as it does on Android.
///
/// A WKWebView's scroll view insets its content by the safe area on its own
/// (`contentInsetAdjustmentBehavior` is `.automatic`, and wry leaves it so),
/// which made the page only as tall as the screen less the status bar and
/// the home indicator -- 778 of an iPhone 17's 874 points -- while the page
/// pads itself for those same edges through `env(safe-area-inset-*)`
/// (`--safe-*`, see `ui/src/lib/phone.svelte.ts`). Both at once left a band
/// of nothing under the bar of apps. `.never` leaves the edges to the page.
pub fn window_built(window: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    /// `UIScrollViewContentInsetAdjustmentNever`.
    const NEVER: isize = 2;

    let set = window.with_webview(|webview| {
        let wk = webview.inner().cast::<AnyObject>();
        if wk.is_null() {
            return;
        }
        // SAFETY: `inner` is the window's WKWebView, alive for the length of
        // this closure, which Tauri runs on the main thread as UIKit wants;
        // `scrollView` is a UIScrollView it owns, checked before use.
        unsafe {
            let scroll: *mut AnyObject = msg_send![wk, scrollView];
            if !scroll.is_null() {
                let _: () = msg_send![scroll, setContentInsetAdjustmentBehavior: NEVER];
            }
        }
    });
    if let Err(e) = set {
        tracing::warn!(error = %e, "the webview was not there to lay out edge to edge");
    }
}
