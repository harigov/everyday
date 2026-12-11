//! Nothing to hold: only an iPhone has an audio session to choose (`ios`).

/// What an engine holds while it runs. Here, nothing.
pub struct Hold(());

impl Hold {
    pub fn take(_microphone: bool) -> Hold {
        Hold(())
    }
}

// Given back as the engine's is, so the engine's code can say so.
impl Drop for Hold {
    fn drop(&mut self) {}
}
