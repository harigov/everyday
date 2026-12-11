//! Do Not Disturb on Windows: the shell's own answer to "may a notification
//! be shown now", the one its toasts follow -- no in a presentation, under
//! Focus assist's quiet hours, or with an app full screen. Asked through
//! shell32 itself, so the crate needs no Windows binding for one call.

pub(super) fn desktop_quiet() -> bool {
    windows_quiet()
}

/// Whether Windows says notifications should wait: `SHQueryUserNotificationState`
/// answering busy (an app full screen), a Direct3D game, presentation mode,
/// or quiet time. Any other answer, or a failed call, is not quiet.
fn windows_quiet() -> bool {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHQueryUserNotificationState(state: *mut i32) -> i32;
    }
    // QUERY_USER_NOTIFICATION_STATE: QUNS_BUSY 2, QUNS_RUNNING_D3D_FULL_SCREEN
    // 3, QUNS_PRESENTATION_MODE 4, QUNS_QUIET_TIME 6.
    let mut state = 0i32;
    // SAFETY: one out-parameter, written by the call; an HRESULT back.
    let result = unsafe { SHQueryUserNotificationState(&mut state) };
    result >= 0 && matches!(state, 2 | 3 | 4 | 6)
}
