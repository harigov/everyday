// `lib/web-voice.ts` and `public/voice-worklet.js`: talking to the assistant
// from a plain browser.
//
// Nothing here has a browser to run in, so the audio is checked where it can
// be checked without one. The worklet is plain JavaScript, run here with
// stand-ins for the three names a worklet scope provides: its resampler (the
// right number of samples, a constant staying that constant, speech kept and
// what is above 8 kHz gone), its frames, and the playback queue and sounds
// ported from the desktop -- the same cases as `playback.rs`'s and `cue.rs`'s
// own tests, since the point of the port is that the rules are the same.
// `web-voice.ts`'s session is then driven against a fake socket, fake audio
// contexts and a fake microphone: what goes over the wire, in what order, and
// that everything is let go of exactly once however the session ends.
//
// What is not checked, and cannot be here: that a real browser's audio thread
// runs the worklet as this does, that Safari lets the contexts start, and
// how the speech sounds.

import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { load, makeCheck } from './harness.mjs'

const { check, ok, finish } = makeCheck()

// ── The worklet ──────────────────────────────────────────────────────────

const workletSource = readFileSync(
  fileURLToPath(new URL('../public/voice-worklet.js', import.meta.url)),
  'utf8',
)

/** The worklet's file evaluated as an audio thread at `rate` would, strict
 *  as a module is, handing back its classes and what it registered. */
function worklet(rate) {
  const registered = {}
  class AudioWorkletProcessor {
    constructor() {
      this.port = {
        posted: [],
        onmessage: null,
        postMessage(message) {
          this.posted.push(message)
        },
      }
    }
  }
  const evaluate = new Function(
    'sampleRate',
    'AudioWorkletProcessor',
    'registerProcessor',
    `"use strict";\n${workletSource}\n;return { Kernel, StreamResampler, Clip, floatToInt16, Framer, Bed, workingLoop, listeningChime, SpeakerQueue, samplesIn }`,
  )
  const parts = evaluate(rate, AudioWorkletProcessor, (name, processor) => {
    registered[name] = processor
  })
  return { ...parts, registered }
}

const w = worklet(48000)

/** Everything `resampler` makes of `input`, pushed `chunk` samples at a time. */
function resample(resampler, input, chunk = input.length) {
  const out = []
  for (let i = 0; i < input.length; i += chunk) {
    resampler.push(input.subarray(i, Math.min(input.length, i + chunk)), (s) => out.push(s))
  }
  return out
}

function tone(rate, hz, seconds, amplitude = 0.5) {
  const samples = new Float32Array(Math.round(rate * seconds))
  for (let i = 0; i < samples.length; i++) {
    samples[i] = amplitude * Math.sin((2 * Math.PI * hz * i) / rate)
  }
  return samples
}

function rms(samples) {
  let sum = 0
  for (const s of samples) sum += s * s
  return Math.sqrt(sum / samples.length)
}

const near = (a, b, within) => Math.abs(a - b) <= within

// floatToInt16
{
  const { floatToInt16 } = w
  check(
    'float to int16: the ends, past them, the middle and silence',
    [0, 1, -1, 2, -2, 0.5, -0.5, NaN, Infinity, -Infinity].map(floatToInt16),
    [0, 32767, -32768, 32767, -32768, 16384, -16384, 0, 32767, -32768],
  )
}

// Framer
{
  const frames = []
  const framer = new w.Framer(480, (frame) => frames.push(frame))
  for (let i = 0; i < 479; i++) framer.add(0.5)
  check('a frame is not sent until it is full', frames.length, 0)
  framer.add(-1)
  framer.add(0.25)
  check('a full frame is sent at once', frames.length, 1)
  const bytes = new Uint8Array(frames[0])
  check('480 samples is 960 bytes', bytes.length, 960)
  check('little-endian: 16384 is 00 40', [bytes[0], bytes[1]], [0x00, 0x40])
  check('little-endian: -32768 is 00 80', [bytes[958], bytes[959]], [0x00, 0x80])
  ok('each frame is a buffer of its own', frames[0] !== framer.buffer)
}

// The microphone's resampler, 48 kHz to 16 kHz
{
  const { StreamResampler, Kernel } = w
  const latency = Math.ceil(new Kernel(48000, 16000).reach / 3) + 1
  const second = resample(new StreamResampler(48000, 16000), new Float32Array(48000)).length
  ok(
    `48 kHz to 16 kHz: a second is 16000 samples less the filter's reach (${second})`,
    second <= 16000 && second >= 16000 - latency,
  )
  const two = resample(new StreamResampler(48000, 16000), new Float32Array(96000)).length
  check('48 kHz to 16 kHz: each further second is exactly 16000 samples', two - second, 16000)

  const speech = tone(48000, 440, 0.5)
  const whole = resample(new StreamResampler(48000, 16000), speech)
  const quanta = resample(new StreamResampler(48000, 16000), speech, 128)
  ok(
    'pushed a render quantum at a time, it makes the same as pushed whole',
    whole.length === quanta.length && whole.every((s, i) => near(s, quanta[i], 1e-9)),
  )

  const dc = resample(new StreamResampler(48000, 16000), new Float32Array(48000).fill(0.5))
  ok(
    'a constant stays that constant once past the silence before the start',
    dc.slice(latency).every((s) => near(s, 0.5, 1e-6)),
  )
  ok('and starts from that silence, not above it', dc[0] < 0.5)

  const keep = rms(resample(new StreamResampler(48000, 16000), tone(48000, 1000, 1)).slice(100))
  ok(`1 kHz comes through at its level (${keep.toFixed(4)})`, near(keep, 0.5 / Math.SQRT2, 0.004))
  const voice = rms(resample(new StreamResampler(48000, 16000), tone(48000, 5000, 1)).slice(100))
  ok(`5 kHz comes through too (${voice.toFixed(4)})`, near(voice, 0.5 / Math.SQRT2, 0.004))
  for (const hz of [9000, 12000, 20000]) {
    const alias = rms(resample(new StreamResampler(48000, 16000), tone(48000, hz, 1)).slice(100))
    ok(
      `${hz / 1000} kHz does not fold back into the speech (${alias.toExponential(1)})`,
      alias < 0.5 * 1e-3,
    )
  }
}

// 44.1 kHz, the same rate, and up from a headset's 8 kHz
{
  const { StreamResampler } = w
  const one = resample(new StreamResampler(44100, 16000), new Float32Array(44100)).length
  const two = resample(new StreamResampler(44100, 16000), new Float32Array(88200)).length
  ok(`44.1 kHz to 16 kHz: a second is 16000 samples (${two - one})`, near(two - one, 16000, 1))
  const dc = resample(new StreamResampler(44100, 16000), new Float32Array(44100).fill(-0.25))
  ok(
    '44.1 kHz: a constant stays that constant',
    dc.slice(30).every((s) => near(s, -0.25, 1e-6)),
  )
  const alias = rms(resample(new StreamResampler(44100, 16000), tone(44100, 12000, 1)).slice(100))
  ok(`44.1 kHz: 12 kHz is gone (${alias.toExponential(1)})`, alias < 0.5 * 1e-3)

  const same = tone(16000, 300, 0.1)
  check(
    '16 kHz to 16 kHz is a copy, with no delay',
    resample(new StreamResampler(16000, 16000), same),
    Array.from(same),
  )

  const up1 = resample(new StreamResampler(8000, 16000), new Float32Array(8000)).length
  const up2 = resample(new StreamResampler(8000, 16000), new Float32Array(16000)).length
  check('8 kHz to 16 kHz: a second is 16000 samples', up2 - up1, 16000)
  const upDc = resample(new StreamResampler(8000, 16000), new Float32Array(8000).fill(0.3))
  ok(
    '8 kHz: a constant stays that constant',
    upDc.slice(60).every((s) => near(s, 0.3, 1e-6)),
  )
}

// The microphone's processor, end to end
{
  const mic = new w.registered['jatayu-mic']()
  const left = new Float32Array(128).fill(0.2)
  const right = new Float32Array(128).fill(0.3)
  for (let i = 0; i < 375; i++) ok('it keeps running', mic.process([[left, right]]) === true)
  const frames = mic.port.posted
  check('a second at 48 kHz is 33 whole frames of 30 ms', frames.length, 33)
  ok(
    'every frame is 960 bytes',
    frames.every((f) => f instanceof ArrayBuffer && f.byteLength === 960),
  )
  const last = new DataView(frames.at(-1))
  const sample = last.getInt16(100, true)
  ok(
    `two channels are averaged: 0.2 and 0.3 is 0.25 (${sample})`,
    near(sample, Math.round(0.25 * 32767), 1),
  )
  check('no input yet is nothing, not a crash', mic.process([[]]), true)
}

// Clips: speech at the voice's rate, read out at the speaker's
{
  const { Clip, Kernel } = w
  const samples = Int16Array.from([0, 16384, -32768, 32767])
  const same = new Clip(samples, 48000, 48000, null)
  const out = new Float32Array(4)
  same.render(out, 0, 0, 4)
  check('the same rate is the samples, scaled', Array.from(out), [0, 0.5, -1, 32767 / 32768])
  check(
    'an empty clip is nothing to play',
    new Clip(new Int16Array(0), 24000, 48000, null).length,
    0,
  )

  const kernel = new Kernel(24000, 48000)
  const flat = new Clip(new Int16Array(24000).fill(16384), 24000, 48000, kernel)
  check('24 kHz to 48 kHz: twice the samples', flat.length, 48000)
  const middle = new Float32Array(1000)
  flat.render(middle, 0, 20000, 1000)
  ok(
    'a constant stays that constant in the middle',
    Array.from(middle).every((s) => near(s, 0.5, 1e-6)),
  )
  const ends = new Float32Array(2)
  flat.render(ends, 0, 0, 1)
  flat.render(ends, 1, 47999, 1)
  ok('and eases in and out at its edges rather than past them', ends[0] < 0.5 && ends[1] < 0.5)

  const speech = new Int16Array(24000)
  for (let i = 0; i < speech.length; i++) {
    speech[i] = Math.round(16384 * Math.sin((2 * Math.PI * 1000 * i) / 24000))
  }
  const up = new Clip(speech, 24000, 48000, kernel)
  const played = new Float32Array(up.length)
  for (let at = 0; at < up.length; at += 128) {
    up.render(played, at, at, Math.min(128, up.length - at))
  }
  const level = rms(played.subarray(1000, 47000))
  ok(
    `1 kHz speech keeps its level going up (${level.toFixed(4)})`,
    near(level, 0.5 / Math.SQRT2, 0.004),
  )

  const odd = new Clip(new Int16Array(22050).fill(1000), 22050, 48000, new Kernel(22050, 48000))
  check('22.05 kHz to 48 kHz: a second is a second', odd.length, 48000)
}

// The playback queue: `playback.rs`'s own cases
{
  const { SpeakerQueue, Bed } = w
  const clip = (values) => ({
    length: values.length,
    render(out, at, from, count) {
      for (let i = 0; i < count; i++) out[at + i] = values[from + i]
    },
  })
  const queue = (chime = []) => new SpeakerQueue(null, Float32Array.from(chime))
  const fill = (q, n, start = 0) => {
    const out = new Float32Array(n).fill(start)
    const written = q.fill(out)
    return { out: Array.from(out), written }
  }

  let q = queue()
  q.push(1, clip([1, 2, 3]))
  q.push(2, clip([4, 5]))
  check('in the order queued', fill(q, 4), { out: [1, 2, 3, 4], written: 4 })
  check('the first is played', q.takeFinished(), [1])
  check('the rest, then silence', fill(q, 4, 9), { out: [5, 0, 0, 0], written: 1 })
  check('the second is played', q.takeFinished(), [2])

  q = queue()
  q.push(7, clip([0.5, 0.5, 0.5, 0.5, 0.5, 0.5]))
  fill(q, 4)
  check('not reported while two samples are still to come', q.takeFinished(), [])
  fill(q, 4)
  check('reported when its last sample has gone', q.takeFinished(), [7])

  q = queue()
  q.push(1, clip([0.5, 0.5, 0.5, 0.5]))
  q.push(2, clip([0.25, 0.25, 0.25, 0.25]))
  fill(q, 4)
  check('ending exactly at the end of a block is reported there', q.takeFinished(), [1])
  fill(q, 4)
  check('and the next in the next block', q.takeFinished(), [2])

  q = queue()
  q.push(1, clip([1]))
  q.push(2, clip([2]))
  q.push(3, clip([3]))
  check('many can end in one block', [fill(q, 8).written, q.takeFinished()], [3, [1, 2, 3]])

  q = queue()
  q.push(1, clip([1, 2, 3, 4]))
  check('playing', fill(q, 2).out, [1, 2])
  q.pause()
  check('a pause is silence', fill(q, 2, 9), { out: [0, 0], written: 0 })
  check('and nothing finishes while held', q.takeFinished(), [])
  q.resume()
  check('resuming carries on where it left off', fill(q, 2).out, [3, 4])
  check('and then it is played', q.takeFinished(), [1])

  q = queue()
  q.push(1, clip([1]))
  q.pause()
  fill(q, 4)
  check('an utterance held by a pause is not played', q.takeFinished(), [])
  q.resume()
  fill(q, 4)
  check('until the pause ends', q.takeFinished(), [1])

  q = queue()
  q.push(1, clip([1, 1, 1, 1]))
  q.push(2, clip([2, 2, 2, 2]))
  fill(q, 2)
  q.clear()
  check('clearing throws the rest away', fill(q, 4, 9), { out: [0, 0, 0, 0], written: 0 })
  check('and what was thrown away is never reported', q.takeFinished(), [])

  q = queue()
  q.push(1, clip([1, 1, 1, 1]))
  q.pause()
  q.clear()
  q.push(2, clip([2, 2]))
  check('clearing ends a pause too', fill(q, 4), { out: [2, 2, 0, 0], written: 2 })
  check('so what comes next is heard', q.takeFinished(), [2])

  q = queue()
  q.push(1, clip([1, 1]))
  q.push(2, clip([2, 2]))
  fill(q, 2)
  q.clear()
  check('what finished before a clear is still reported', q.takeFinished(), [1])

  q = queue()
  q.push(1, clip([]))
  check('an empty utterance with nothing ahead is played at once', q.takeFinished(), [1])

  q = queue()
  q.push(1, clip([1, 1, 1, 1]))
  q.push(2, clip([]))
  q.push(3, clip([3, 3]))
  fill(q, 4)
  check('an empty one waits its turn behind audio', q.takeFinished(), [1, 2])
  fill(q, 4)
  check('and what follows it comes after', q.takeFinished(), [3])

  // The working sound.
  q = new SpeakerQueue(new Bed(1000), new Float32Array(0))
  q.setWorking(true)
  const pulse = fill(q, 1000)
  check('none of the working sound is speech', pulse.written, 0)
  ok(
    'its pulse is heard',
    pulse.out.some((s) => s !== 0),
  )
  q.push(1, clip([0.5, 0.5, 0.5, 0.5]))
  check('speech is never mixed with it', fill(q, 4).out, [0.5, 0.5, 0.5, 0.5])
  q.push(2, clip([0.25, 0.25, 0.25, 0.25]))
  q.pause()
  check('a hold is silence, the working sound too', fill(q, 4, 9).out, [0, 0, 0, 0])

  q = new SpeakerQueue(new Bed(1000), new Float32Array(0))
  q.setWorking(true)
  fill(q, 700)
  q.setWorking(false)
  ok(
    'the working sound fades out and is gone when told',
    fill(q, 200, 1)
      .out.slice(100)
      .every((s) => s === 0),
  )

  // The listening sound.
  q = queue([0.25, 0.5, 0.25])
  check('the listening sound waits to be asked for', fill(q, 4, 9).out, [0, 0, 0, 0])
  q.playChime()
  check('none of it is speech', fill(q, 2), { out: [0.25, 0.5], written: 0 })
  check('the rest of it, then silence', fill(q, 4).out, [0.25, 0, 0, 0])
  check('once, not round again', fill(q, 4).out, [0, 0, 0, 0])
  check('it is not an utterance anybody waits on', q.takeFinished(), [])

  q = queue([0.25, 0.25])
  q.push(1, clip([0.5, 0.5, 0.5, 0.5]))
  fill(q, 1)
  q.playChime()
  check('mixed over speech, never cutting it off', fill(q, 4), {
    out: [0.75, 0.75, 0.5, 0],
    written: 3,
  })
  check('and the speech is reported at its end', q.takeFinished(), [1])

  q = queue([0.5, 0.5])
  q.push(1, clip([0.75, 0.75, 0.75, 0.75]))
  q.pause()
  q.playChime()
  check('not held by a pause, which is about speech', fill(q, 3, 9), {
    out: [0.5, 0.5, 0],
    written: 0,
  })
  q.resume()
  q.playChime()
  check('and never past full scale', fill(q, 2).out, [1, 1])

  const chime = [0.25, -0.25, 0.125]
  const withChime = new SpeakerQueue(new Bed(1000), Float32Array.from(chime))
  const without = new SpeakerQueue(new Bed(1000), new Float32Array(0))
  for (const each of [withChime, without]) {
    each.setWorking(true)
    fill(each, 600)
  }
  withChime.playChime()
  const sounded = fill(withChime, 5).out
  const alone = fill(without, 5).out
  ok(
    'the working sound is in its pulse',
    alone.some((s) => s !== 0),
  )
  ok(
    'the listening sound over the working sound is both',
    chime.every((c, i) => near(sounded[i], Math.fround(alone[i] + c), 1e-6)),
  )
  check('and then the working sound alone', sounded.slice(3), alone.slice(3))

  q = queue([0.125, 0.25, 0.375, 0.5])
  q.playChime()
  fill(q, 2)
  q.playChime()
  check('asking again while it sounds does not restart it', fill(q, 2).out, [0.375, 0.5])
  q.playChime()
  check('once it has gone it can be asked for again', fill(q, 2).out, [0.125, 0.25])

  q = queue([0.25, 0.25, 0.25, 0.25])
  q.playChime()
  fill(q, 2)
  q.clear()
  check('clearing stops the listening sound', fill(q, 4, 9).out, [0, 0, 0, 0])
  q.playChime()
  check('and it can be asked for again after', fill(q, 4).out, [0.25, 0.25, 0.25, 0.25])

  q = queue()
  q.playChime()
  check('no listening sound plays nothing for it', fill(q, 4, 9).out, [0, 0, 0, 0])
}

// The two sounds: `cue.rs`'s own cases
{
  const { workingLoop, listeningChime, Bed, samplesIn } = w
  const RATE = 48000
  const peak = (samples) => samples.reduce((most, s) => Math.max(most, Math.abs(s)), 0)
  const crossings = (samples) => {
    let n = 0
    for (let i = 1; i < samples.length; i++) if (samples[i - 1] < 0 !== samples[i] < 0) n++
    return n
  }

  const round = workingLoop(RATE)
  check('one round is 1.6 s', round.length, 76800)
  const lead = samplesIn(0.45, RATE)
  ok(
    'a short wait hears nothing',
    round.subarray(0, lead).every((s) => s === 0),
  )
  const loudest = peak(round)
  ok(`the pulse is soft (${loudest})`, loudest > 0.05 && loudest <= 0.1 + 1e-6)
  check('it loops without a step', round.at(-1), 0)
  check('lengths are worked out as the Rust does (f32)', samplesIn(0.09, RATE), 4320)

  for (const rate of [8000, 16000, 22050, 24000, 44100, 48000]) {
    const seconds = listeningChime(rate).length / rate
    ok(`the chime is a quarter of a second at ${rate} Hz (${seconds})`, near(seconds, 0.25, 0.002))
  }
  ok('no rate is next to no sound, not a crash', listeningChime(0).length <= 4)
  for (const rate of [16000, 48000]) {
    const chime = listeningChime(rate)
    const top = peak(chime)
    ok(`the chime is soft but not silent at ${rate} Hz (${top})`, top > 0.1 && top <= 0.18 + 1e-6)
  }
  for (const rate of [16000, 44100, 48000]) {
    const chime = listeningChime(rate)
    const tail = samplesIn(0.04, rate)
    ok(
      `the chime starts and ends in silence at ${rate} Hz`,
      chime[0] === 0 && chime.subarray(chime.length - tail).every((s) => s === 0),
    )
  }
  {
    const chime = listeningChime(RATE)
    const steepest = (0.18 * 2 * Math.PI * 2 * 880) / RATE
    let widest = 0
    for (let i = 1; i < chime.length; i++)
      widest = Math.max(widest, Math.abs(chime[i] - chime[i - 1]))
    ok(`the chime has nothing to click on (${widest} ≤ ${steepest})`, widest <= steepest)
    const note = samplesIn(0.09, RATE)
    const gap = samplesIn(0.03, RATE)
    const first = chime.subarray(0, note)
    const between = chime.subarray(note, note + gap)
    const second = chime.subarray(note + gap, note + gap + note)
    ok(
      'two notes, not one',
      between.every((s) => s === 0),
    )
    ok('the second note is the higher', crossings(second) > crossings(first))
    const hz = (samples) => crossings(samples) / 2 / 0.09
    ok(`the first note is E5 (${hz(first)})`, near(hz(first), 659.25, 40))
    ok(`the second note is A5 (${hz(second)})`, near(hz(second), 880, 40))
  }

  let bed = new Bed(RATE)
  let out = new Float32Array(480).fill(1)
  bed.fill(out, 0)
  ok(
    'off, the working sound is silence',
    out.every((s) => s === 0),
  )

  bed = new Bed(RATE)
  bed.set(true)
  out = new Float32Array(round.length * 2)
  bed.fill(out, 0)
  ok(
    'on, it loops the round from its pause',
    out.subarray(0, round.length).every((s, i) => s === round[i]) &&
      out.subarray(round.length).every((s, i) => s === round[i]),
  )

  bed = new Bed(RATE)
  bed.set(true)
  bed.fill(new Float32Array(lead + samplesIn(0.7, RATE) / 2), 0)
  bed.set(false)
  const fade = samplesIn(0.03, RATE)
  out = new Float32Array(fade + 480)
  bed.fill(out, 0)
  ok('stopping fades rather than cuts', peak(out.subarray(0, fade)) > 0)
  ok('the fade falls', peak(out.subarray(fade / 2, fade)) < peak(out.subarray(0, fade / 2)) + 1e-6)
  ok(
    'and then it is gone',
    out.subarray(fade).every((s) => s === 0),
  )

  bed = new Bed(RATE)
  bed.set(true)
  bed.fill(new Float32Array(RATE), 0)
  bed.set(false)
  bed.set(true)
  out = new Float32Array(480).fill(1)
  bed.fill(out, 0)
  ok(
    'starting again begins with the pause',
    out.every((s) => s === 0),
  )

  bed = new Bed(RATE)
  bed.set(true)
  bed.fillIdle(new Float32Array(RATE), 0, true)
  bed.set(false)
  out = new Float32Array(480).fill(1)
  bed.fillIdle(out, 0, false)
  ok(
    'silence while something else plays',
    out.every((s) => s === 0),
  )
  bed.fillIdle(out, 0, true)
  ok(
    'and speech cut the fade short for good',
    out.every((s) => s === 0),
  )
  bed.set(true)
  bed.fillIdle(new Float32Array(RATE / 2), 0, false)
  bed.fillIdle(out, 0, true)
  ok(
    'the next round starts from its pause',
    out.every((s) => s === 0),
  )

  out = new Float32Array(8).fill(9)
  new Bed(RATE).fillIdle(out, 5, false)
  check('only what is past the speech is written', Array.from(out), [9, 9, 9, 9, 9, 0, 0, 0])
}

// The speaker's processor, end to end
{
  const Speaker = w.registered['jatayu-speaker']
  const speaker = new Speaker()
  const posted = speaker.port.posted
  const quantum = () => {
    const out = [new Float32Array(128), new Float32Array(128)]
    speaker.process([], [out])
    return out
  }
  const tell = (message) => speaker.port.onmessage({ data: message })

  // 2400 samples at 24 kHz is 4800 at 48 kHz: 37.5 render quanta.
  tell({ type: 'play', utterance: 1, rate: 24000, samples: new Int16Array(2400).fill(8192) })
  let quanta = 0
  while (posted.length === 0 && quanta < 100) {
    const [left, right] = quantum()
    quanta += 1
    if (quanta === 10) {
      ok('speech is heard', near(left[64], 0.25, 1e-6))
      ok(
        'in both channels',
        left.every((s, i) => s === right[i]),
      )
    }
  }
  check('reported in the quantum its last sample went out', quanta, 38)
  check('as played, by number', posted.shift(), { type: 'played', utterances: [1] })

  tell({ type: 'play', utterance: 2, rate: 24000, samples: new Int16Array(0) })
  check('an empty utterance with nothing ahead is played at once', posted.shift(), {
    type: 'played',
    utterances: [2],
  })
  tell({ type: 'play', utterance: 3, rate: 0, samples: new Int16Array(10) })
  check('one at a rate nobody can play is not left waiting', posted.shift(), {
    type: 'played',
    utterances: [3],
  })

  tell({ type: 'play', utterance: 4, rate: 48000, samples: new Int16Array(256).fill(100) })
  tell({ type: 'pause' })
  for (let i = 0; i < 20; i++) quantum()
  check('nothing finishes while paused', posted.length, 0)
  tell({ type: 'resume' })
  quantum()
  quantum()
  check('it finishes once resumed', posted.shift(), { type: 'played', utterances: [4] })

  tell({ type: 'play', utterance: 5, rate: 22050, samples: new Int16Array(4000).fill(100) })
  quantum()
  tell({ type: 'clear' })
  for (let i = 0; i < 100; i++) quantum()
  check('a cleared utterance is never reported', posted.length, 0)

  tell({ type: 'working', on: true })
  let heard = false
  for (let i = 0; i < 1000; i++) heard ||= quantum()[0].some((s) => s !== 0)
  ok('the working sound plays while nothing else does', heard)
  tell({ type: 'working', on: false })
  for (let i = 0; i < 20; i++) quantum()
  ok(
    'and stops when turned off',
    quantum()[0].every((s) => s === 0),
  )

  tell({ type: 'chime' })
  ok('the chime sounds', quantum()[0].some((s) => s !== 0) || quantum()[0].some((s) => s !== 0))
  check('and is not reported', posted.length, 0)
}

// ── web-voice.ts ─────────────────────────────────────────────────────────

const { module: voice, close } = await load('/src/lib/web-voice.ts')
const {
  browserCanTalk,
  browserVoiceActive,
  microphoneTrouble,
  openBrowserVoice,
  parsePlayFrame,
  readServerMessage,
  refuseRequest,
  setBrowserVoiceMuted,
  setBrowserVoiceScreen,
  stopBrowserVoice,
} = voice

ok('Node is not a browser that can talk', browserCanTalk() === false)

/** A play frame as the computer builds one (`crate::frames::play_frame`). */
function playFrame(utterance, rate, samples, extra = 0) {
  const buffer = new ArrayBuffer(12 + samples.length * 2 + extra)
  const view = new DataView(buffer)
  view.setBigUint64(0, BigInt(utterance), true)
  view.setUint32(8, rate, true)
  samples.forEach((s, i) => view.setInt16(12 + i * 2, s, true))
  return buffer
}

// parsePlayFrame
{
  const frame = parsePlayFrame(playFrame(9, 24000, [1, -2, 32767, -32768]))
  check(
    'a play frame reads back',
    [frame.utterance, frame.sampleRate, Array.from(frame.samples)],
    [9, 24000, [1, -2, 32767, -32768]],
  )
  check('too short to be one is nothing', parsePlayFrame(new ArrayBuffer(11)), null)
  const empty = parsePlayFrame(playFrame(1, 16000, []))
  check('nothing to play is still a frame', [empty.utterance, empty.samples.length], [1, 0])
  check(
    'a stray odd byte is dropped',
    Array.from(parsePlayFrame(playFrame(2, 16000, [5, 6], 1)).samples),
    [5, 6],
  )
  check(
    'a large utterance number',
    parsePlayFrame(playFrame(2 ** 40, 16000, [])).utterance,
    2 ** 40,
  )
}

// readServerMessage, refuseRequest, microphoneTrouble
{
  check('a message', readServerMessage('{"type":"working","on":true}'), {
    type: 'working',
    on: true,
  })
  check('not JSON is nothing', readServerMessage('{oops'), null)
  check('JSON without a type is nothing', readServerMessage('{"on":true}'), null)
  check('a bare value is nothing', readServerMessage('3'), null)
  check('null is nothing', readServerMessage('null'), null)

  check('typing is refused, by id', refuseRequest({ type: 'typeText', id: 4, text: 'hi' }), {
    type: 'typeResult',
    id: 4,
    error: 'This device cannot type.',
  })
  check('so is reading a selection', refuseRequest({ type: 'selectedText', id: 5 }), {
    type: 'selectionResult',
    id: 5,
    error: 'This device cannot read a selection.',
  })
  check('anything else needs no answer', refuseRequest({ type: 'chime' }), null)

  ok(
    'refused: allow the microphone',
    microphoneTrouble({ name: 'NotAllowedError' }).includes('Allow the microphone'),
  )
  ok('no microphone', microphoneTrouble({ name: 'NotFoundError' }).startsWith('No microphone'))
  ok('in use', microphoneTrouble({ name: 'NotReadableError' }).includes('Another app'))
  ok('anything else reads as refused', microphoneTrouble('?').includes('Allow the microphone'))
}

// ── A session, against a fake browser ────────────────────────────────────

/** Everything the fakes saw, reset per session. */
const world = {}
function freshWorld() {
  Object.assign(world, {
    contexts: [],
    nodes: [],
    sockets: [],
    tracks: [],
    wakeLocks: [],
    listeners: new Map(),
    constraints: null,
    refuse: null,
  })
}
freshWorld()

class FakeContext {
  constructor(options) {
    this.options = options
    this.state = 'suspended'
    this.resumed = 0
    this.closed = 0
    this.destination = { destination: true }
    this.modules = []
    this.audioWorklet = { addModule: async (url) => void this.modules.push(url) }
    world.contexts.push(this)
  }
  resume() {
    this.resumed += 1
    if (this.state !== 'closed') this.state = 'running'
    return Promise.resolve()
  }
  close() {
    this.closed += 1
    this.state = 'closed'
    return Promise.resolve()
  }
  createMediaStreamSource(stream) {
    return { stream, connect() {}, disconnect() {} }
  }
}
// What `browserCanTalk` looks for.
FakeContext.prototype.audioWorklet = null

class FakeNode {
  constructor(context, name, options) {
    Object.assign(this, { context, name, options, connected: [], disconnected: 0 })
    this.port = {
      sent: [],
      onmessage: null,
      postMessage(message, transfer) {
        this.sent.push({ message, transfer })
      },
    }
    world.nodes.push(this)
  }
  connect(node) {
    this.connected.push(node)
    return node
  }
  disconnect() {
    this.disconnected += 1
  }
}

class FakeSocket {
  constructor(url) {
    Object.assign(this, { url, readyState: 0, sent: [], closes: [], bufferedAmount: 0 })
    world.sockets.push(this)
  }
  send(data) {
    this.sent.push(data)
  }
  close(code) {
    this.closes.push(code)
    this.readyState = 3
  }
  // The test's side of it.
  connect() {
    this.readyState = 1
    this.onopen?.({})
  }
  say(message) {
    this.onmessage?.({ data: JSON.stringify(message) })
  }
  drop() {
    this.readyState = 3
    this.onclose?.({})
  }
  texts() {
    return this.sent.filter((d) => typeof d === 'string').map((d) => JSON.parse(d))
  }
  binaries() {
    return this.sent.filter((d) => d instanceof ArrayBuffer)
  }
}

function define(name, value) {
  Object.defineProperty(globalThis, name, { value, configurable: true, writable: true })
}
define('window', { isSecureContext: true, AudioContext: FakeContext })
define('AudioWorkletNode', FakeNode)
define('WebSocket', FakeSocket)
define('document', {
  visibilityState: 'visible',
  addEventListener: (type, listener) => world.listeners.set(type, listener),
  removeEventListener: (type, listener) => {
    if (world.listeners.get(type) === listener) world.listeners.delete(type)
  },
})
define('navigator', {
  userAgent: 'node',
  mediaDevices: {
    getUserMedia: async (constraints) => {
      world.constraints = constraints
      if (world.refuse) throw world.refuse
      const track = {
        stopped: 0,
        onended: null,
        stop() {
          this.stopped += 1
        },
      }
      world.tracks.push(track)
      return { getTracks: () => [track], getAudioTracks: () => [track] }
    },
  },
  wakeLock: {
    request: async (type) => {
      const lock = { type, released: 0, addEventListener() {} }
      lock.release = async () => void (lock.released += 1)
      world.wakeLocks.push(lock)
      return lock
    },
  },
})

const settle = () => new Promise((resolve) => setTimeout(resolve, 0))
const URL_ = 'wss://computer.tailnet:7400/v1/voice?device=1'
const SCREEN = { app: 'mail' }

/** Begin a session; `connectFirst` connects the socket before the audio is
 *  ready rather than after. */
function begin(events, connectFirst = false) {
  freshWorld()
  const opening = openBrowserVoice(URL_, 'conversation-1', SCREEN, (e) => events.push(e))
  opening.catch(() => {})
  const socket = world.sockets.at(-1)
  if (connectFirst) socket.connect()
  return { opening, socket }
}

/** A session open and running. */
async function running(events) {
  const { opening, socket } = begin(events)
  await settle()
  socket.connect()
  socket.say({ type: 'opened' })
  await opening
  return {
    socket,
    mic: world.nodes.find((n) => n.name === 'jatayu-mic'),
    speaker: world.nodes.find((n) => n.name === 'jatayu-speaker'),
  }
}

/** Everything let go of, once. */
async function letGo(what, socket) {
  await settle()
  check(
    `${what}: both contexts closed, once each`,
    world.contexts.map((c) => c.closed),
    [1, 1],
  )
  check(
    `${what}: the microphone stopped, once`,
    world.tracks.map((t) => t.stopped),
    world.tracks.map(() => 1),
  )
  ok(`${what}: the socket closed`, socket.readyState === 3)
  check(
    `${what}: the screen let go of, once`,
    world.wakeLocks.map((l) => l.released),
    [1],
  )
  ok(`${what}: no session`, !browserVoiceActive())
  ok(`${what}: nothing left listening for the page`, !world.listeners.has('visibilitychange'))
}

const frame = () => new ArrayBuffer(960)

// The whole of a session that goes well.
{
  const events = []
  const { opening, socket } = begin(events, true)
  // Inside the tap, before anything has been awaited.
  check('both contexts made at once', world.contexts.length, 2)
  check(
    'and resumed at once',
    world.contexts.map((c) => c.resumed),
    [1, 1],
  )
  check('the microphone asked for at once', world.constraints, {
    audio: {
      echoCancellation: true,
      noiseSuppression: true,
      autoGainControl: true,
      channelCount: 1,
    },
  })
  check(
    'the worklet fetched into each at once',
    world.contexts.map((c) => c.modules),
    [['/voice-worklet.js'], ['/voice-worklet.js']],
  )
  check('the socket opened on the address given', socket.url, URL_)
  check('for binary as array buffers', socket.binaryType, 'arraybuffer')
  check('nothing is said before the audio is ready', socket.sent.length, 0)
  ok('a session is under way', browserVoiceActive())

  const busy = await openBrowserVoice(URL_, 'conversation-2', null, () => {}).catch((e) => e)
  check('only one at a time', [busy.name, busy.code], ['VaultError', 'busy'])

  await settle()
  check('then it opens the conversation', socket.texts(), [
    { type: 'open', conversationId: 'conversation-1', onScreen: SCREEN },
  ])
  const mic = world.nodes.find((n) => n.name === 'jatayu-mic')
  const speaker = world.nodes.find((n) => n.name === 'jatayu-speaker')
  check(
    'the microphone worklet is mono',
    [mic.options.channelCount, mic.options.channelCountMode],
    [1, 'explicit'],
  )
  ok('the speaker plays to the speakers', speaker.connected[0] === speaker.context.destination)
  ok('on its own context', speaker.context !== mic.context)
  mic.port.onmessage({ data: frame() })
  check('no microphone before the computer says it is open', socket.binaries().length, 0)

  let resolved = false
  void opening.then(() => (resolved = true))
  await settle()
  ok('not open until the computer says so', !resolved)
  socket.say({ type: 'opened' })
  await opening
  check('opening tells no events', events, [])

  const sent = frame()
  mic.port.onmessage({ data: sent })
  ok('the microphone goes to the computer', socket.binaries().at(-1) === sent)

  setBrowserVoiceMuted(true)
  check('muting is said', socket.texts().at(-1), { type: 'muted', muted: true })
  mic.port.onmessage({ data: frame() })
  check('and while muted nothing of the microphone goes', socket.binaries().length, 1)
  setBrowserVoiceMuted(false)
  mic.port.onmessage({ data: frame() })
  check(
    'unmuted, it goes again',
    [socket.texts().at(-1), socket.binaries().length],
    [{ type: 'muted', muted: false }, 2],
  )

  setBrowserVoiceScreen({ app: 'feed' })
  check('what is on screen is said', socket.texts().at(-1), {
    type: 'screen',
    onScreen: { app: 'feed' },
  })
  setBrowserVoiceScreen(null)
  check('and nothing on screen', socket.texts().at(-1), { type: 'screen', onScreen: null })

  socket.onmessage({ data: playFrame(3, 24000, [10, -10, 300]) })
  const play = speaker.port.sent.at(-1)
  check(
    'speech goes to the speaker',
    [
      play.message.type,
      play.message.utterance,
      play.message.rate,
      Array.from(play.message.samples),
    ],
    ['play', 3, 24000, [10, -10, 300]],
  )
  ok('its samples handed over, not copied', play.transfer[0] === play.message.samples.buffer)

  for (const type of ['pause', 'resume', 'clear', 'chime']) {
    socket.say({ type })
    check(`${type} goes to the speaker`, speaker.port.sent.at(-1).message, { type })
  }
  socket.say({ type: 'working', on: true })
  check('working goes to the speaker', speaker.port.sent.at(-1).message, {
    type: 'working',
    on: true,
  })

  speaker.port.onmessage({ data: { type: 'played', utterances: [3, 4] } })
  check('played utterances are said, in order', socket.texts().slice(-2), [
    { type: 'played', utterance: 3 },
    { type: 'played', utterance: 4 },
  ])

  socket.say({ type: 'event', event: { type: 'state', state: 'listening' } })
  socket.say({ type: 'event', event: { type: 'heard', text: 'hello' } })
  check('events pass through unchanged', events, [
    { type: 'state', state: 'listening' },
    { type: 'heard', text: 'hello' },
  ])

  socket.say({ type: 'typeText', id: 8, text: 'x' })
  check('typing is refused', socket.texts().at(-1), {
    type: 'typeResult',
    id: 8,
    error: 'This device cannot type.',
  })
  socket.say({ type: 'selectedText', id: 9 })
  check('and so is a selection', socket.texts().at(-1), {
    type: 'selectionResult',
    id: 9,
    error: 'This device cannot read a selection.',
  })
  socket.onmessage({ data: 'not json' })
  socket.onmessage({ data: new ArrayBuffer(3) })
  ok('what cannot be read is dropped', browserVoiceActive())

  await stopBrowserVoice()
  check('stopping asks the computer', socket.texts().at(-1), { type: 'stop' })
  check('and lets go of the microphone at once', world.tracks[0].stopped, 1)
  check('and its context', world.contexts[0].closed, 1)
  await stopBrowserVoice()
  check('asking twice asks once', socket.texts().filter((t) => t.type === 'stop').length, 1)
  ok('the session goes on until it says it has ended', browserVoiceActive())

  socket.say({ type: 'event', event: { type: 'ended', error: null } })
  check('its ended is the last event', events.at(-1), { type: 'ended', error: null })
  await letGo('ended on request', socket)
  socket.drop()
  socket.say({ type: 'event', event: { type: 'ended', error: 'again' } })
  check('nothing after it', events.filter((e) => e.type === 'ended').length, 1)
  await stopBrowserVoice()
  setBrowserVoiceMuted(true)
  setBrowserVoiceScreen(null)
  ok('and every call is safe with no session', !browserVoiceActive())
}

// The computer refuses.
{
  const events = []
  const { opening, socket } = begin(events)
  await settle()
  socket.connect()
  socket.say({ type: 'failed', code: 'locked', message: 'The vault is locked.' })
  const error = await opening.catch((e) => e)
  check(
    'failed rejects with its code and message',
    [error.name, error.code, error.message],
    ['VaultError', 'locked', 'The vault is locked.'],
  )
  check('and tells no events', events, [])
  await letGo('failed', socket)
}

// The socket closes before the session opens.
{
  const events = []
  const { opening, socket } = begin(events)
  socket.drop()
  const error = await opening.catch((e) => e)
  check(
    'unreachable',
    [error.code, error.message],
    ['network', 'Could not reach the computer for a voice conversation.'],
  )
  check('no events', events, [])
  await letGo('unreachable', socket)
}

// The microphone is refused.
{
  const events = []
  freshWorld()
  world.refuse = Object.assign(new Error('denied'), { name: 'NotAllowedError' })
  const opening = openBrowserVoice(URL_, 'conversation-1', null, (e) => events.push(e))
  const socket = world.sockets.at(-1)
  socket.connect()
  const error = await opening.catch((e) => e)
  check('refused microphone', error.code, 'microphone')
  ok('says to allow it', error.message.includes('Allow the microphone'))
  check('the conversation was never opened', socket.texts(), [])
  check('no events', events, [])
  await letGo('microphone refused', socket)
}

// The browser will not make the audio nodes.
{
  const events = []
  const { opening, socket } = begin(events, true)
  const made = globalThis.AudioWorkletNode
  globalThis.AudioWorkletNode = class {
    constructor() {
      throw new Error('InvalidStateError')
    }
  }
  const error = await opening.catch((e) => e)
  globalThis.AudioWorkletNode = made
  check('no audio nodes is no audio', error.code, 'unavailable')
  check('the conversation was never opened', socket.texts(), [])
  await letGo('no audio nodes', socket)
}

// The connection goes mid-conversation.
{
  const events = []
  const { socket } = await running(events)
  socket.drop()
  check('lost, once', events, [
    { type: 'ended', error: 'The connection to the computer was lost.' },
  ])
  await letGo('lost', socket)
}

// The connection stalls: audio piles up behind it.
{
  const events = []
  const { socket, mic } = await running(events)
  socket.bufferedAmount = 10_000_000
  mic.port.onmessage({ data: frame() })
  check('a stalled link is a lost one', events, [
    { type: 'ended', error: 'The connection to the computer was lost.' },
  ])
  await letGo('stalled', socket)
}

// The browser stops the microphone.
{
  const events = []
  const { socket } = await running(events)
  world.tracks[0].onended()
  check('the session is asked to stop', socket.texts().at(-1), { type: 'stop' })
  socket.say({ type: 'event', event: { type: 'ended', error: null } })
  check('and ended says why', events, [{ type: 'ended', error: 'The microphone stopped.' }])
  await letGo('microphone stopped', socket)
}
{
  const events = []
  const { socket } = await running(events)
  world.tracks[0].onended()
  socket.say({ type: 'event', event: { type: 'ended', error: 'The vault was locked.' } })
  check('unless the session ended for something else', events, [
    { type: 'ended', error: 'The vault was locked.' },
  ])
}
{
  const events = []
  const { socket } = await running(events)
  world.tracks[0].onended()
  socket.drop()
  check('the microphone, even when the socket goes first', events, [
    { type: 'ended', error: 'The microphone stopped.' },
  ])
}
{
  const events = []
  const { socket } = await running(events)
  await stopBrowserVoice()
  socket.drop()
  check('asked to stop and the socket went: nothing wrong', events, [
    { type: 'ended', error: null },
  ])
}
{
  const events = []
  const { opening, socket } = begin(events)
  await settle()
  socket.connect()
  world.tracks[0].onended()
  const error = await opening.catch((e) => e)
  check(
    'the microphone stopping before it opens fails the open',
    [error.code, error.message],
    ['microphone', 'The microphone stopped.'],
  )
}

// Stopped before it opens.
{
  const events = []
  const { opening, socket } = begin(events)
  await stopBrowserVoice()
  await opening
  ok('the open resolves', true)
  ok('and the session is gone at once', !browserVoiceActive())
  await settle()
  check('then ended, the only event', events, [{ type: 'ended', error: null }])
  check('nothing was said to the computer', socket.texts(), [])
  await letGo('stopped while opening', socket)
}
{
  const events = []
  const { opening, socket } = begin(events, true)
  setBrowserVoiceMuted(true)
  setBrowserVoiceScreen({ app: 'notes' })
  await settle()
  check('muted and on screen before it opened go with the open', socket.texts(), [
    { type: 'open', conversationId: 'conversation-1', onScreen: { app: 'notes' } },
    { type: 'muted', muted: true },
  ])
  await stopBrowserVoice()
  check('stopped once open has gone: the computer is asked', socket.texts().at(-1), {
    type: 'stop',
  })
  socket.say({ type: 'opened' })
  await opening
  socket.say({ type: 'event', event: { type: 'ended', error: null } })
  check('and its ended comes through', events, [{ type: 'ended', error: null }])
  await letGo('stopped after open was sent', socket)
}

await close()
finish('web-voice')
