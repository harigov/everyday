//! The engine workers' supervision, tested with a worker that has no engines
//! in it.
//!
//! A worker is this very test binary, started again with arguments that run
//! only [`worker_entry`] below, which turns it into one. Its environment says
//! `JATAYU_INFER_FAKE=1`, so it answers the test operations: an echo, a wait,
//! an abort, a null write, a hang, a panic. That is enough to see what a
//! crash, a hang, a kill from outside and a restart do to the calls that are
//! waiting, with no model on the machine and no graphics card. See
//! `jatayu_service::infer`.
#![cfg(unix)]

use jatayu_service::error::{CommandError, codes};
use jatayu_service::infer::{self, Config, Kind, Limits, Pool, Req};
use jatayu_service::speech::detect::{Detected, SpeechDetector, Tuning};
use std::ffi::OsString;
use std::time::{Duration, Instant};

const WORKER_VAR: &str = "JATAYU_INFER_TEST_WORKER";

/// When this binary is started as a worker, this is the one test it runs, and
/// it never comes back. In an ordinary run it passes at once.
#[test]
fn worker_entry() {
    if std::env::var_os(WORKER_VAR).is_none() {
        return;
    }
    let _ = infer::worker::main();
    std::process::exit(0);
}

fn limits() -> Limits {
    Limits {
        tick: Duration::from_millis(50),
        backoff_base: Duration::from_millis(20),
        backoff_max: Duration::from_millis(200),
        breaker_pause: Duration::from_secs(60),
        ..Limits::default()
    }
}

fn config(limits: Limits) -> Config {
    let exe = std::env::current_exe().expect("the test binary has a path");
    let mut config = Config::new(exe, std::env::temp_dir());
    config.args = ["--exact", "worker_entry", "--nocapture", "--test-threads=1"]
        .into_iter()
        .map(OsString::from)
        .collect();
    config.env = vec![
        (OsString::from("JATAYU_INFER_FAKE"), OsString::from("1")),
        (OsString::from(WORKER_VAR), OsString::from("1")),
    ];
    config.limits = limits;
    config
}

fn pool() -> Pool {
    Pool::new(config(limits()))
}

fn echo(pool: &Pool, text: &str) -> Result<String, CommandError> {
    let reply = pool.call(Kind::Onnx, &Req::Echo { text: text.into() }, &[])?;
    Ok(reply.header["text"].as_str().unwrap_or_default().to_string())
}

fn health_of(pool: &Pool, kind: &str) -> infer::LaneHealth {
    pool.health().into_iter().find(|h| h.kind == kind).expect("every kind has a lane")
}

/// Wait for `condition` for up to ten seconds.
fn eventually(mut condition: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    false
}

#[test]
fn a_worker_is_started_by_the_first_call_and_not_before() {
    let pool = pool();
    assert!(!pool.running(Kind::Onnx));
    assert_eq!(health_of(&pool, "onnx").state, "stopped");

    assert_eq!(echo(&pool, "hello").unwrap(), "hello");
    assert!(pool.running(Kind::Onnx));
    assert!(!pool.running(Kind::Llama), "the other kinds are left alone");
    let health = health_of(&pool, "onnx");
    assert_eq!(health.state, "ready");
    assert!(health.pid.is_some());
    assert_eq!(health.crashes_total, 0);
}

#[test]
fn an_abort_fails_the_call_in_a_sentence_and_the_next_call_works() {
    let pool = pool();
    assert_eq!(echo(&pool, "before").unwrap(), "before");
    let first_pid = health_of(&pool, "onnx").pid;

    let error = pool.call(Kind::Onnx, &Req::Abort, &[]).unwrap_err();
    assert_eq!(error.code, codes::INTERNAL);
    assert!(error.message.contains("starting again"), "{}", error.message);

    // This process is alive to read that, and the next call is answered by a
    // fresh worker.
    assert_eq!(echo(&pool, "after").unwrap(), "after");
    let health = health_of(&pool, "onnx");
    assert_eq!(health.crashes_total, 1);
    assert_ne!(health.pid, first_pid);
    let how = health.last_exit.expect("it says how the last one ended");
    assert!(how.contains("abort"), "{how}");
}

#[test]
fn a_native_crash_is_survived_and_named() {
    let pool = pool();
    let error = pool.call(Kind::Onnx, &Req::Segv, &[]).unwrap_err();
    assert_eq!(error.code, codes::INTERNAL);
    assert_eq!(echo(&pool, "again").unwrap(), "again");
    // A debug build's check on the write stops the process with an abort before
    // the processor can fault; either way it is a signal, and it is named.
    let how = health_of(&pool, "onnx").last_exit.unwrap();
    assert!(how.contains("signal"), "{how}");
}

#[test]
fn a_panic_is_an_error_and_the_worker_carries_on() {
    let pool = pool();
    assert_eq!(echo(&pool, "x").unwrap(), "x");
    let pid = health_of(&pool, "onnx").pid;
    let error = pool.call(Kind::Onnx, &Req::Panic, &[]).unwrap_err();
    assert_eq!(error.code, codes::PANIC);
    assert!(!error.message.contains("fake engine"), "a panic's words are not passed on");
    assert_eq!(echo(&pool, "y").unwrap(), "y");
    let health = health_of(&pool, "onnx");
    assert_eq!(health.pid, pid, "the same worker answered");
    assert_eq!(health.crashes_total, 0);
}

#[test]
fn a_kill_from_outside_is_told_from_a_crash() {
    let pool = std::sync::Arc::new(pool());
    assert_eq!(echo(&pool, "x").unwrap(), "x");
    let pid = health_of(&pool, "onnx").pid.expect("it is running");

    let waiting = {
        let pool = pool.clone();
        std::thread::spawn(move || pool.call(Kind::Onnx, &Req::Slow { ms: 20_000 }, &[]))
    };
    std::thread::sleep(Duration::from_millis(500));
    // What the system's memory killer does.
    // SAFETY: a signal to a process this test started.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };

    let error = waiting.join().unwrap().unwrap_err();
    assert_eq!(error.code, codes::INTERNAL);
    assert_eq!(echo(&pool, "back").unwrap(), "back");
    let how = health_of(&pool, "onnx").last_exit.unwrap();
    assert!(how.contains("signal 9"), "{how}");
}

#[test]
fn a_worker_that_keeps_crashing_is_left_alone_until_the_administrator_says() {
    let mut limits = limits();
    limits.breaker_crashes = 2;
    let pool = Pool::new(config(limits));

    assert_eq!(pool.call(Kind::Onnx, &Req::Abort, &[]).unwrap_err().code, codes::INTERNAL);
    assert_eq!(pool.call(Kind::Onnx, &Req::Abort, &[]).unwrap_err().code, codes::INTERNAL);

    // Paused: calls fail at once, and say whom to ask.
    let started = Instant::now();
    let error = echo(&pool, "no").unwrap_err();
    assert_eq!(error.code, codes::UNREACHABLE);
    assert!(error.message.contains("administrator"), "{}", error.message);
    assert!(started.elapsed() < Duration::from_secs(2), "it did not wait");
    let health = health_of(&pool, "onnx");
    assert_eq!(health.state, "paused");
    assert!(health.paused_for_secs.is_some());

    pool.restart(Kind::Onnx);
    assert_eq!(echo(&pool, "yes").unwrap(), "yes");
    assert_eq!(health_of(&pool, "onnx").state, "ready");
}

#[test]
fn a_hung_worker_is_killed_by_the_watchdog() {
    let mut limits = limits();
    limits.long_hard = Duration::from_millis(400);
    let pool = Pool::new(config(limits));

    let started = Instant::now();
    let error = pool.call(Kind::Onnx, &Req::Hang, &[]).unwrap_err();
    assert_eq!(error.code, codes::INTERNAL);
    assert!(started.elapsed() < Duration::from_secs(10));

    assert_eq!(echo(&pool, "alive").unwrap(), "alive");
    let how = health_of(&pool, "onnx").last_exit.unwrap();
    assert!(how.contains("took too long"), "{how}");
}

#[test]
fn a_call_that_gives_up_leaves_the_worker_running() {
    let pool = pool();
    let error = pool
        .call_within(Kind::Onnx, &Req::Slow { ms: 3_000 }, &[], Duration::from_millis(200))
        .unwrap_err();
    assert_eq!(error.code, codes::TIMED_OUT);
    assert!(pool.running(Kind::Onnx));
    assert_eq!(echo(&pool, "still here").unwrap(), "still here");
    assert_eq!(health_of(&pool, "onnx").crashes_total, 0);
}

#[test]
fn a_large_answer_comes_back_whole() {
    let pool = pool();
    let reply = pool.call(Kind::Onnx, &Req::Big { mb: 5 }, &[]).unwrap();
    assert_eq!(reply.payload.len(), 5 * 1024 * 1024);
    assert!(reply.payload.iter().all(|b| *b == 0xAB));
}

#[test]
fn the_worker_does_not_inherit_the_password() {
    // SAFETY: set before this test's pool starts a worker, and read only by it;
    // no other test of this file looks at this variable.
    unsafe { std::env::set_var("JATAYU_PASSWORD", "not-for-the-worker") };
    let pool = pool();
    let reply =
        pool.call(Kind::Onnx, &Req::EnvHas { name: "JATAYU_PASSWORD".into() }, &[]).unwrap();
    assert_eq!(reply.header["set"], false);
    // What the config gave it on purpose is there.
    let reply =
        pool.call(Kind::Onnx, &Req::EnvHas { name: "JATAYU_INFER_FAKE".into() }, &[]).unwrap();
    assert_eq!(reply.header["set"], true);
    // SAFETY: as above.
    unsafe { std::env::remove_var("JATAYU_PASSWORD") };
}

#[test]
fn a_test_operation_is_refused_by_a_worker_that_is_not_a_fake() {
    let mut config = config(limits());
    config.env.retain(|(name, _)| name != "JATAYU_INFER_FAKE");
    let pool = Pool::new(config);
    let error = echo(&pool, "x").unwrap_err();
    assert_eq!(error.code, codes::UNSUPPORTED);
}

#[cfg(target_os = "linux")]
#[test]
fn a_worker_ends_when_the_pool_does() {
    let pool = pool();
    assert_eq!(echo(&pool, "x").unwrap(), "x");
    let pid = health_of(&pool, "onnx").pid.expect("it is running");
    drop(pool);
    let gone = eventually(|| !std::path::Path::new(&format!("/proc/{pid}")).exists());
    assert!(gone, "worker {pid} is still there");
}

#[test]
fn a_detector_session_survives_its_worker_being_killed() {
    let pool: &'static Pool = Box::leak(Box::new(pool()));
    let tuning = Tuning {
        end_of_turn_seconds: 0.5,
        min_speech_seconds: 0.05,
        max_turn_seconds: 30.0,
        min_voiced_seconds: 0.0,
    };
    let mut detector = infer::vad::build(pool, tuning).expect("a detector opens");

    let loud = vec![30_000i16; 512];
    let quiet = vec![0i16; 512];
    // One utterance: eight loud windows, then quiet.
    let utterance = |detector: &mut Box<dyn SpeechDetector>| -> Vec<Detected> {
        let mut found = Vec::new();
        for _ in 0..8 {
            found.extend(detector.push(&loud));
        }
        found.extend(detector.push(&quiet));
        found
    };
    let ended = |found: &[Detected]| -> Option<(u64, usize)> {
        found.iter().find_map(|d| match d {
            Detected::Ended { samples, start_ms } if !samples.is_empty() => {
                Some((*start_ms, samples.len()))
            }
            _ => None,
        })
    };

    let first = ended(&utterance(&mut detector)).expect("the first utterance ends");
    let first_over_ms = first.0 + (first.1 as u64) * 1000 / 16_000;

    let pid = pool.health().into_iter().find(|h| h.kind == "onnx").and_then(|h| h.pid).unwrap();
    // SAFETY: a signal to a process this test started.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };

    // The stream carries on: some windows are lost while the worker is down,
    // and then an utterance is heard again, on the same clock.
    let mut second = None;
    let heard = eventually(|| {
        let found = utterance(&mut detector);
        second = ended(&found);
        second.is_some()
    });
    assert!(heard, "the detector never recovered");
    let second = second.unwrap();
    assert!(
        second.0 >= first_over_ms,
        "starts stay on one clock: {} after an utterance that ended at {first_over_ms}",
        second.0
    );
}

#[test]
fn a_personal_installation_has_no_pool_and_cannot_make_one() {
    // This process never set the host mode.
    assert!(infer::pool().is_none());
    let config = Config::new(std::path::PathBuf::from("/nonexistent"), std::env::temp_dir());
    assert_eq!(infer::enable(config), Err(infer::InferError::NotMultiUser));
    assert!(infer::pool().is_none());
}
