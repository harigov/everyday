//! The calls into Swift. Each hands over a channel to answer on and waits.

use std::ffi::{CStr, CString, c_char, c_void};
use std::time::Duration;

use tokio::sync::oneshot;

use crate::{Error, Result, Said, Segment, Status, Voice, read};

/// The longest a language's model may take to arrive. It carries on without
/// us after this, so asking again later finds it further along.
const DOWNLOAD: Duration = Duration::from_secs(15 * 60);

/// The longest a list of the voices may take.
const LIST: Duration = Duration::from_secs(30);

/// How long hearing or saying may take beyond the length of what it is: a
/// recogniser that has to fetch its model first is mostly this.
const GRACE: Duration = Duration::from_secs(120);

type Done = unsafe extern "C" fn(*mut c_void, *const c_char, *const i16, isize, u32);

// `swift/Sources/Exports.swift`.
unsafe extern "C" {
    fn jatayu_speech_status(context: *mut c_void, done: Done);
    fn jatayu_speech_voices(context: *mut c_void, done: Done);
    fn jatayu_speech_prepare(language: *const c_char, context: *mut c_void, done: Done);
    fn jatayu_speech_hear(
        samples: *const i16,
        count: isize,
        language: *const c_char,
        expect: *const c_char,
        context: *mut c_void,
        done: Done,
    );
    fn jatayu_speech_say(
        text: *const c_char,
        voice: *const c_char,
        context: *mut c_void,
        done: Done,
    );
}

/// One answer: the JSON, and the samples that came with it.
struct Answered {
    json: String,
    said: Said,
}

/// Swift's way back. Called once for each call, on whatever thread it ended.
unsafe extern "C" fn answered(
    context: *mut c_void,
    json: *const c_char,
    samples: *const i16,
    count: isize,
    rate: u32,
) {
    // SAFETY: `context` is the channel `ask` made and gave away, and Swift
    // answers each call once, so this is the one time it is taken back.
    let sender = unsafe { Box::from_raw(context.cast::<oneshot::Sender<Answered>>()) };
    // SAFETY: Swift hands over a string that ends in a nought, for the length
    // of this call.
    let json = unsafe { CStr::from_ptr(json) }.to_string_lossy().into_owned();
    let samples = match usize::try_from(count) {
        // SAFETY: `count` samples at `samples`, for the length of this call.
        Ok(count) if count > 0 && !samples.is_null() => unsafe {
            std::slice::from_raw_parts(samples, count).to_vec()
        },
        _ => Vec::new(),
    };
    // Nobody waiting any more is no failure: they gave up.
    let _ = sender.send(Answered { json, said: Said { samples, sample_rate: rate } });
}

/// Make a call and hand back where its answer will arrive. `call` is given
/// what to pass on as the context and the function to answer with.
fn ask(call: impl FnOnce(*mut c_void, Done)) -> oneshot::Receiver<Answered> {
    let (sender, receiver) = oneshot::channel::<Answered>();
    call(Box::into_raw(Box::new(sender)).cast(), answered);
    receiver
}

async fn wait(receiver: oneshot::Receiver<Answered>, limit: Duration) -> Result<Answered> {
    match tokio::time::timeout(limit, receiver).await {
        Ok(Ok(answered)) => Ok(answered),
        Ok(Err(_)) => Err(Error::Failed("the system's speech did not answer".into())),
        Err(_) => Err(Error::Failed("the system's speech did not answer in time".into())),
    }
}

/// `text` for Swift: without any nought inside it, which would end it early.
fn c_text(text: &str) -> CString {
    let bytes: Vec<u8> = text.bytes().filter(|b| *b != 0).collect();
    CString::new(bytes).unwrap_or_default()
}

/// The same for what may be left out: empty is none, on the other side.
fn c_option(text: Option<&str>) -> CString {
    c_text(text.unwrap_or_default())
}

/// What this device can do, at once.
pub fn status() -> Status {
    // SAFETY: as declared; it answers before it returns.
    let mut answer = ask(|context, done| unsafe { jatayu_speech_status(context, done) });
    let status = match answer.try_recv() {
        Ok(answered) => read(&answered.json),
        Err(_) => Err(Error::Failed("the system's speech did not answer".into())),
    };
    status.unwrap_or_else(|e| {
        let no = || crate::Availability { available: false, reason: Some(e.to_string()) };
        Status { hearing: no(), speaking: no() }
    })
}

/// The voices to choose from, the one used when none is named first.
pub async fn voices() -> Result<Vec<Voice>> {
    // SAFETY: as declared.
    let answer = ask(|context, done| unsafe { jatayu_speech_voices(context, done) });
    read(&wait(answer, LIST).await?.json)
}

/// Have the system fetch its model of `language` -- the device's own when
/// `None` -- unless it has it.
pub async fn prepare(language: Option<&str>) -> Result<()> {
    let language = c_option(language);
    let answer = ask(|context, done| {
        // SAFETY: as declared; `language` outlives the call, which copies it.
        unsafe { jatayu_speech_prepare(language.as_ptr(), context, done) }
    });
    read::<serde_json::Value>(&wait(answer, DOWNLOAD).await?.json).map(|_| ())
}

/// What was said in `samples`, 16 kHz mono, in `language` -- the device's own
/// when `None` -- leaning towards the words in `expect`. Fetches the
/// language's model first when the system has none yet.
pub async fn hear(
    samples: &[i16],
    language: Option<&str>,
    expect: &[String],
) -> Result<Vec<Segment>> {
    let length = Duration::from_secs(samples.len() as u64 / 16_000);
    let language = c_option(language);
    let expect = c_text(&serde_json::to_string(expect).unwrap_or_default());
    let answer = ask(|context, done| {
        // SAFETY: as declared; everything pointed at outlives the call, which
        // copies it.
        unsafe {
            jatayu_speech_hear(
                samples.as_ptr(),
                samples.len() as isize,
                language.as_ptr(),
                expect.as_ptr(),
                context,
                done,
            );
        }
    });
    read(&wait(answer, length + GRACE).await?.json)
}

/// `text` in `voice` ([`Voice::id`]), or the usual one when `None` or gone,
/// at its own pace.
pub async fn say(text: &str, voice: Option<&str>) -> Result<Said> {
    let limit = Duration::from_secs(text.len() as u64 / 10) + GRACE;
    let (text, voice) = (c_text(text), c_option(voice));
    let answer = ask(|context, done| {
        // SAFETY: as declared; both outlive the call, which copies them.
        unsafe { jatayu_speech_say(text.as_ptr(), voice.as_ptr(), context, done) }
    });
    let answered = wait(answer, limit).await?;
    read::<serde_json::Value>(&answered.json)?;
    Ok(answered.said)
}
