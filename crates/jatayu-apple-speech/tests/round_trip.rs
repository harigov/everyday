//! The device says a sentence and hears itself: the whole of this crate, on a
//! real Mac. Nothing is played.
//!
//! Not under the usual harness, which runs tests off the main thread and
//! leaves that one waiting: the voices answer on the main queue, so the main
//! thread runs it here, as an app's does, and the test runs on another.
//!
//! A Mac that cannot hear -- older than macOS 26, or one the recogniser does
//! not run on -- is a pass that says so, unless `JATAYU_MUST_HEAR` is set.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRunLoopRun();
    }
    std::thread::spawn(|| {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let passed = std::panic::catch_unwind(|| runtime.block_on(round_trip())).is_ok();
        std::process::exit(if passed { 0 } else { 1 });
    });
    // SAFETY: no arguments, and this is the main thread. It never returns:
    // the thread above ends the process.
    unsafe { CFRunLoopRun() };
}

#[cfg(target_os = "macos")]
async fn round_trip() {
    use jatayu_apple_speech::{hear, prepare, say, status, voices};

    let status = status();
    println!("status: {status:?}");
    let voices = voices().await.expect("the voices");
    println!("{} voices, the usual one {:?}", voices.len(), voices.first());
    assert!(status.speaking.available && !voices.is_empty());

    // An American voice, so that the recogniser asked for American English
    // hears what it knows; the machine's own may be anything.
    let voice = voices.iter().find(|v| v.language == "en-US").expect("an American voice");
    let sentence = "The weather in Paris is lovely this morning.";
    let said = say(sentence, Some(&voice.id)).await.expect("said");
    let seconds = said.samples.len() as f32 / said.sample_rate as f32;
    println!("{} said it in {seconds:.1} s at {} Hz", voice.name, said.sample_rate);
    assert!((1.0..10.0).contains(&seconds), "{seconds} s of audio");
    assert!(said.samples.iter().any(|s| s.unsigned_abs() > 1000), "it was silent");
    // A voice that is not there any more is the usual one.
    assert!(!say("Hello.", Some("no.such.voice")).await.expect("said").samples.is_empty());
    assert!(say("", None).await.is_err(), "nothing to say");

    if !status.hearing.available {
        assert!(std::env::var_os("JATAYU_MUST_HEAR").is_none(), "this Mac cannot hear");
        println!("not heard: {:?}", status.hearing.reason);
        return;
    }
    prepare(Some("en-US")).await.expect("the model");
    let heard = hear(&at_16k(&said.samples, said.sample_rate), Some("en-US"), &["Paris".into()])
        .await
        .expect("heard");
    println!("heard: {heard:?}");
    let words: String = heard.iter().map(|s| s.text.to_lowercase() + " ").collect();
    assert!(words.contains("weather") && words.contains("paris"), "{words}");
    let last = heard.last().expect("a segment").end_ms as f32 / 1000.0;
    assert!(last <= seconds + 0.5, "words {last} s into {seconds} s");
    // Silence is nothing said, and not a failure.
    assert!(hear(&[0; 32_000], Some("en"), &[]).await.expect("silence").is_empty());
    assert!(hear(&[0; 16_000], Some("tlh"), &[]).await.is_err(), "nobody hears Klingon");
}

/// Straight lines between samples: plenty for a test sentence.
#[cfg(target_os = "macos")]
fn at_16k(samples: &[i16], rate: u32) -> Vec<i16> {
    let step = f64::from(rate) / 16_000.0;
    (0..(samples.len() as f64 / step) as usize)
        .map(|i| {
            let at = i as f64 * step;
            let (k, part) = (at as usize, at.fract());
            let next = samples.get(k + 1).copied().unwrap_or_default();
            (f64::from(samples[k]) * (1.0 - part) + f64::from(next) * part) as i16
        })
        .collect()
}
