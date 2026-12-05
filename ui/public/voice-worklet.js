// The two halves of a voice conversation in a browser that run on its audio
// thread: the microphone, brought down to what the computer listens to, and
// the speaker, playing what the computer says back.
//
// Loaded by `src/lib/web-voice.ts` with `audioWorklet.addModule`, once into
// each of its two AudioContexts. A plain file in `public/` rather than a
// module in the bundle because a worklet is fetched by address, and the
// page's policy (`script-src 'self'`) refuses one made from a blob: URL --
// the way bundlers usually ship them. So it is plain JavaScript, outside the
// typed project and the linter, and `scripts/web-voice.test.mjs` runs it in a
// sandbox with stand-ins for the three names a worklet scope provides
// (`AudioWorkletProcessor`, `registerProcessor`, `sampleRate`).
//
// 'jatayu-mic': whatever rate the context runs at -- 48 kHz on most phones,
// 44.1 kHz on some, 16 or 8 kHz with a Bluetooth headset's microphone -- to
// 16 kHz mono, filtered first so nothing above 8 kHz folds back down into the
// speech, then as little-endian 16-bit frames of 480 samples (30 ms, the
// desktop engine's batch), each handed to the page to send.
//
// 'jatayu-speaker': the desktop's own playback queue
// (`crates/jatayu-app/src/audio/playback.rs`) and its two sounds
// (`crates/jatayu-service/src/voice/cue.rs`), ported rule for rule, so that
// pausing, clearing and the order utterances are reported played in are the
// same here as on the desktop. Speech arrives at whatever rate the voice made
// it and is converted to the context's rate here, a block at a time as it is
// played, so the page's thread never does that work and a long sentence never
// holds up the audio thread converting it whole.

// ── Rates ────────────────────────────────────────────────────────────────

/** What the computer listens to: `jatayu_service::speech::SAMPLE_RATE`. */
const LISTEN_RATE = 16000

/** Microphone samples per frame sent: 30 ms at 16 kHz, as the desktop's
 *  engine batches them (`BATCH_SAMPLES` in `audio/engine.rs`). */
const FRAME_SAMPLES = 480

/** How many zero crossings of the filter's sinc are kept on each side. More
 *  is a steeper filter and more work: sixteen gives a transition of about
 *  2.5 kHz going down from 48 kHz, so 7.2 kHz of speech is kept and what is
 *  above 8.4 kHz is gone, for about a hundred multiplies a sample -- nothing,
 *  even on a phone. */
const ZERO_CROSSINGS = 16

/** Where the filter is centred, as a share of the lower rate's half: a
 *  little under it, so the transition band ends near that half and not past
 *  it. */
const PASSBAND = 0.9

/** Points the filter's shape is tabulated at per input sample; everything
 *  between is read by a straight line between two of them. */
const TABLE_RESOLUTION = 512

/**
 * A windowed-sinc low-pass filter for going from `fromRate` to `toRate`,
 * tabulated once. Its cutoff is below the lower of the two rates' halves:
 * going down it keeps what is above the new half from folding back as
 * aliasing, and going up it keeps the copies of the spectrum that
 * interpolation makes from being heard.
 *
 * `reach` is how far it extends on each side, in input samples. Its weights
 * are not scaled to sum to one: whoever sums them divides by their total, so
 * a constant signal stays exactly that constant whatever the phase.
 */
class Kernel {
  constructor(fromRate, toRate) {
    const step = fromRate / toRate
    // In cycles per input sample.
    const cutoff = (PASSBAND / 2) * Math.min(1, 1 / step)
    this.reach = ZERO_CROSSINGS / (2 * cutoff)
    const size = Math.ceil(this.reach * TABLE_RESOLUTION) + 2
    this.table = new Float64Array(size)
    for (let i = 0; i < size; i++) {
      const x = i / TABLE_RESOLUTION
      if (x >= this.reach) break
      const u = 2 * cutoff * x
      const sinc = u === 0 ? 1 : Math.sin(Math.PI * u) / (Math.PI * u)
      // Blackman: zero at the edge, and stopband attenuation of about 74 dB.
      const w = x / this.reach
      const taper = 0.42 + 0.5 * Math.cos(Math.PI * w) + 0.08 * Math.cos(2 * Math.PI * w)
      this.table[i] = sinc * taper
    }
  }

  /** The filter's weight `distance` input samples from its centre. */
  weight(distance) {
    const x = Math.abs(distance) * TABLE_RESOLUTION
    const i = Math.floor(x)
    if (i + 1 >= this.table.length) return 0
    const a = this.table[i]
    return a + (this.table[i + 1] - a) * (x - i)
  }
}

/**
 * A continuous stream from one rate to another: the microphone's. Output
 * sample `n` is the filtered input at position `n × fromRate / toRate`, so
 * there is no drift however long it runs, and the only delay is the filter's
 * reach (about a millisecond). Before the first sample is silence.
 */
class StreamResampler {
  constructor(fromRate, toRate) {
    this.same = fromRate === toRate
    this.kernel = this.same ? null : new Kernel(fromRate, toRate)
    this.step = fromRate / toRate
    /** Input not yet finished with; `held` samples of it are real. */
    this.buffer = new Float32Array(4096)
    this.held = 0
    /** Where the next output falls, in samples from `buffer[0]`. */
    this.next = 0
  }

  /** Feed more input, calling `emit` with each output sample it makes. */
  push(input, emit) {
    if (this.same) {
      for (let i = 0; i < input.length; i++) emit(input[i])
      return
    }
    if (this.held + input.length > this.buffer.length) {
      const grown = new Float32Array(Math.max(this.buffer.length * 2, this.held + input.length))
      grown.set(this.buffer.subarray(0, this.held))
      this.buffer = grown
    }
    this.buffer.set(input, this.held)
    this.held += input.length

    const { kernel, buffer, step } = this
    const reach = kernel.reach
    // An output needs every input its filter reaches: none past what is held.
    while (Math.floor(this.next + reach) < this.held) {
      const centre = this.next
      const lo = Math.ceil(centre - reach)
      const hi = Math.floor(centre + reach)
      let sum = 0
      let total = 0
      for (let k = lo; k <= hi; k++) {
        const w = kernel.weight(k - centre)
        total += w
        // Below zero is before the stream began, which is silence.
        if (k >= 0) sum += buffer[k] * w
      }
      emit(total > 0 ? sum / total : 0)
      this.next += step
    }
    // What no output will reach back to again is let go of.
    const keep = Math.floor(this.next - reach)
    if (keep > 0) {
      buffer.copyWithin(0, keep, this.held)
      this.held -= keep
      this.next -= keep
    }
  }
}

/**
 * One finished utterance to play, at the rate the voice made it, read out at
 * the context's rate a block at a time (`render`). Output sample `n` is the
 * filtered input at `n × fromRate / toRate`, with silence either side of the
 * clip: centred, so the sentence starts on time rather than a filter's delay
 * late. `length` is how many output samples it is.
 */
class Clip {
  constructor(samples, fromRate, toRate, kernel) {
    this.samples = samples
    this.kernel = fromRate === toRate ? null : kernel
    this.step = fromRate / toRate
    this.length =
      samples.length === 0
        ? 0
        : this.kernel
          ? Math.max(1, Math.round(samples.length / this.step))
          : samples.length
  }

  /** Write output samples `from`..`from + count` into `out` at `at`. */
  render(out, at, from, count) {
    const samples = this.samples
    if (!this.kernel) {
      for (let i = 0; i < count; i++) out[at + i] = samples[from + i] / 32768
      return
    }
    const { kernel, step } = this
    const reach = kernel.reach
    const last = samples.length - 1
    for (let i = 0; i < count; i++) {
      const centre = (from + i) * step
      const lo = Math.ceil(centre - reach)
      const hi = Math.floor(centre + reach)
      let sum = 0
      let total = 0
      for (let k = lo; k <= hi; k++) {
        const w = kernel.weight(k - centre)
        total += w
        if (k >= 0 && k <= last) sum += samples[k] * w
      }
      out[at + i] = total > 0 ? sum / total / 32768 : 0
    }
  }
}

/** Nothing to play: what a clip at a rate nobody can convert becomes, so
 *  whoever waits for it to be played is not left waiting -- as the desktop
 *  queues speech it could not convert (`Control::Play` in `engine.rs`). */
const SILENT_CLIP = { length: 0, render() {} }

/**
 * A sample in -1..1 as a 16-bit one. Past full scale is held at full scale,
 * and the two halves are scaled to their own ends (-32768 and 32767) so that
 * full scale either way is reachable and nothing wraps. Not a number --
 * which a broken filter upstream could make -- is silence.
 */
function floatToInt16(sample) {
  if (Number.isNaN(sample)) return 0
  const clamped = Math.max(-1, Math.min(1, sample))
  return Math.round(clamped < 0 ? clamped * 0x8000 : clamped * 0x7fff)
}

/**
 * Microphone samples, gathered into frames of `size` little-endian 16-bit
 * samples -- written byte by byte, so the wire's order does not depend on
 * the machine's -- each handed to `send` as an ArrayBuffer the moment it is
 * full.
 */
class Framer {
  constructor(size, send) {
    this.size = size
    this.send = send
    this.begin()
  }

  begin() {
    this.buffer = new ArrayBuffer(this.size * 2)
    this.view = new DataView(this.buffer)
    this.filled = 0
  }

  add(sample) {
    this.view.setInt16(this.filled * 2, floatToInt16(sample), true)
    this.filled += 1
    if (this.filled === this.size) {
      const full = this.buffer
      this.begin()
      this.send(full)
    }
  }
}

// ── The two sounds, from `crates/jatayu-service/src/voice/cue.rs` ────────
//
// Same constants, same formulas. Lengths are worked out in single precision
// as the Rust does, so a round is the same number of samples here as there.

const TAU = 2 * Math.PI

const PERIOD_SECONDS = 1.6
const LEAD_SECONDS = 0.45
const PULSE_SECONDS = 0.7
const TONES = [
  [392.0, 1.0],
  [587.33, 0.35],
]
const PEAK = 0.1
const FADE_SECONDS = 0.03

const CHIME_NOTES = [659.25, 880.0]
const CHIME_NOTE_SECONDS = 0.09
const CHIME_GAP_SECONDS = 0.03
const CHIME_TAIL_SECONDS = 0.04
const CHIME_OVERTONE = 0.25
const CHIME_PEAK = 0.18

/** `(seconds * rate) as usize` with both as `f32`, as `cue.rs` writes it. */
function samplesIn(seconds, rate) {
  return Math.max(0, Math.floor(Math.fround(Math.fround(seconds) * Math.fround(rate))))
}

/** One round of the working sound at `sampleRate`: a pause, then one soft
 *  pulse of a low note and its fifth (`working_loop`). */
function workingLoop(sampleRate) {
  const rate = Math.max(1, sampleRate)
  const len = samplesIn(PERIOD_SECONDS, rate)
  const lead = samplesIn(LEAD_SECONDS, rate)
  const pulse = Math.max(1, samplesIn(PULSE_SECONDS, rate))
  const totalWeight = TONES.reduce((sum, [, weight]) => sum + weight, 0)
  const round = new Float32Array(len)
  for (let i = lead; i < Math.min(len, lead + pulse); i++) {
    // A raised cosine: no edge to click on at either end.
    const phase = (i - lead) / pulse
    const envelope = 0.5 - 0.5 * Math.cos(TAU * phase)
    const t = i / rate
    let tone = 0
    for (const [hz, weight] of TONES) tone += weight * Math.sin(TAU * hz * t)
    round[i] = PEAK * envelope * (tone / totalWeight)
  }
  return round
}

/** The listening sound at `sampleRate`: two soft rising notes, about a
 *  quarter of a second, silent at both ends (`listening_chime`). */
function listeningChime(sampleRate) {
  const rate = Math.max(1, sampleRate)
  const note = Math.max(1, samplesIn(CHIME_NOTE_SECONDS, rate))
  const gap = samplesIn(CHIME_GAP_SECONDS, rate)
  const tail = samplesIn(CHIME_TAIL_SECONDS, rate)
  const weight = 1 + CHIME_OVERTONE
  const chime = new Float32Array(CHIME_NOTES.length * note + (CHIME_NOTES.length - 1) * gap + tail)
  let at = 0
  CHIME_NOTES.forEach((hz, index) => {
    for (let i = 0; i < note; i++) {
      const phase = i / note
      const envelope = 0.5 - 0.5 * Math.cos(TAU * phase)
      const t = i / rate
      const tone = (Math.sin(TAU * hz * t) + CHIME_OVERTONE * Math.sin(TAU * 2 * hz * t)) / weight
      chime[at + i] = CHIME_PEAK * envelope * tone
    }
    at += note
    // The gap and the tail are already silence.
    if (index + 1 < CHIME_NOTES.length) at += gap
  })
  return chime
}

/**
 * The working sound as a transport plays it (`Bed`): looped under nothing,
 * never over speech, faded out rather than cut, and started each time from
 * its pause so a short wait is quiet.
 */
class Bed {
  constructor(sampleRate) {
    this.samples = workingLoop(sampleRate)
    this.position = 0
    this.on = false
    /** Samples left of a fade-out under way. */
    this.fading = 0
    this.fade = Math.max(1, samplesIn(FADE_SECONDS, Math.max(1, sampleRate)))
  }

  set(on) {
    if (on === this.on) return
    this.on = on
    if (on) {
      this.position = 0
      this.fading = 0
    } else {
      this.fading = this.fade
    }
  }

  /** Fill `out` from `from` on: the sound when the transport is `idle` --
   *  nothing queued, nothing held -- and silence when not, which also cuts
   *  any fade short (speech is starting, and louder than a cut) and starts
   *  the next round from its pause. */
  fillIdle(out, from, idle) {
    if (idle) {
      this.fill(out, from)
    } else {
      this.fading = 0
      this.position = 0
      out.fill(0, from)
    }
  }

  fill(out, from) {
    if (this.samples.length === 0 || (!this.on && this.fading === 0)) {
      out.fill(0, from)
      return
    }
    for (let i = from; i < out.length; i++) {
      let gain = 0
      if (this.on) {
        gain = 1
      } else if (this.fading > 0) {
        this.fading -= 1
        gain = this.fading / this.fade
      }
      out[i] = this.samples[this.position] * gain
      this.position = (this.position + 1) % this.samples.length
    }
  }
}

// ── The playback queue, from `crates/jatayu-app/src/audio/playback.rs` ──

/**
 * What is waiting to come out of the speaker: utterances in the order they
 * came, each with a marker at its end so the page can say exactly when the
 * last sample of one has been handed to the output. `fill` is called once a
 * render quantum; everything else between them.
 *
 * Under the speech, when there is none, the working sound can play (`bed`);
 * over everything, once, the listening sound (`chime`), which is not speech,
 * so it is neither reported nor held by a pause, and it is mixed in rather
 * than queued, so it never cuts speech off or waits for it.
 *
 * A clip is anything with a `length` in output samples and
 * `render(out, at, from, count)`.
 */
class SpeakerQueue {
  constructor(bed, chime) {
    this.segments = []
    this.paused = false
    /** Utterances whose last sample has gone out, oldest first. */
    this.finished = []
    this.bed = bed
    this.chime = chime
    /** How much of the chime has gone out: its length or more when it is
     *  not sounding. */
    this.chimeAt = chime.length
  }

  setWorking(on) {
    if (this.bed) this.bed.set(on)
  }

  /** Play the listening sound from its start -- but not again while it is
   *  sounding already: restarting it mid-note would click. */
  playChime() {
    if (this.chimeAt >= this.chime.length) this.chimeAt = 0
  }

  /** Queue an utterance after whatever is queued. One with nothing in it is
   *  finished at once if nothing is ahead of it, and when the audio ahead of
   *  it has gone if something is, so reports keep the order utterances came
   *  in. */
  push(utterance, clip) {
    if (clip.length === 0 && this.segments.length === 0) {
      this.finished.push(utterance)
      return
    }
    this.segments.push({ utterance, clip, position: 0 })
  }

  /** Hold where it is: silence until resumed, and nothing finishes. */
  pause() {
    this.paused = true
  }

  resume() {
    this.paused = false
  }

  /** Throw away everything queued, and the hold too: what is said next is
   *  not meant to wait on a pause that was about what was said before. What
   *  is thrown away is never reported played -- it was not. The listening
   *  sound goes too: whatever asked to clear is about the person talking. */
  clear() {
    this.paused = false
    this.chimeAt = this.chime.length
    this.segments.length = 0
  }

  /** Fill `out`: speech, then the working sound (or silence) for the rest,
   *  then the listening sound over all of it. Returns how many samples were
   *  speech. Every utterance whose last sample lands in `out`, even exactly
   *  at its end, is finished by the time this returns. */
  fill(out) {
    let written = 0
    while (!this.paused) {
      const segment = this.segments[0]
      if (!segment) break
      const left = segment.clip.length - segment.position
      if (left > 0) {
        if (written === out.length) break
        const count = Math.min(left, out.length - written)
        segment.clip.render(out, written, segment.position, count)
        segment.position += count
        written += count
        if (segment.position < segment.clip.length) continue
      }
      // Either the last of it just went, or it was empty to begin with.
      this.segments.shift()
      this.finished.push(segment.utterance)
    }
    if (this.bed) {
      // Speech comes first, and a hold is a hold on everything.
      this.bed.fillIdle(out, written, !this.paused && this.segments.length === 0)
    } else {
      out.fill(0, written)
    }
    this.mixChime(out)
    return written
  }

  /** Add the next of the listening sound, if it is sounding, held at full
   *  scale rather than past it. */
  mixChime(out) {
    const left = this.chime.length - this.chimeAt
    if (left <= 0) return
    const count = Math.min(left, out.length)
    for (let i = 0; i < count; i++) {
      out[i] = Math.max(-1, Math.min(1, out[i] + this.chime[this.chimeAt + i]))
    }
    this.chimeAt += count
  }

  /** What has finished since last asked, oldest first. */
  takeFinished() {
    const done = this.finished
    this.finished = []
    return done
  }
}

// ── The processors ───────────────────────────────────────────────────────

/** Turns this context's microphone into frames for the computer, posted to
 *  the page as transferred ArrayBuffers. The node is made mono
 *  (`channelCount: 1`, explicit) by the page, so the browser downmixes; a
 *  second channel that arrives anyway is averaged in. */
class MicProcessor extends AudioWorkletProcessor {
  constructor() {
    super()
    this.resampler = new StreamResampler(sampleRate, LISTEN_RATE)
    this.framer = new Framer(FRAME_SAMPLES, (frame) => this.port.postMessage(frame, [frame]))
    this.emit = (sample) => this.framer.add(sample)
    this.mono = new Float32Array(128)
  }

  process(inputs) {
    const channels = inputs[0]
    if (channels && channels.length > 0) {
      let samples = channels[0]
      if (channels.length > 1) {
        if (this.mono.length !== samples.length) this.mono = new Float32Array(samples.length)
        for (let i = 0; i < samples.length; i++) {
          let sum = 0
          for (let c = 0; c < channels.length; c++) sum += channels[c][i]
          this.mono[i] = sum / channels.length
        }
        samples = this.mono
      }
      this.resampler.push(samples, this.emit)
    }
    return true
  }
}

/**
 * Plays what the computer says. Told by the page, in order:
 *
 *   {type: 'play', utterance, rate, samples: Int16Array}
 *   {type: 'pause'} {type: 'resume'} {type: 'clear'}
 *   {type: 'working', on} {type: 'chime'}
 *
 * and tells it {type: 'played', utterances: [..]} whenever utterances have
 * gone out to the end, oldest first.
 */
class SpeakerProcessor extends AudioWorkletProcessor {
  constructor() {
    super()
    this.queue = new SpeakerQueue(new Bed(sampleRate), listeningChime(sampleRate))
    /** One filter per voice's rate, made the first time it is heard. */
    this.kernels = new Map()
    this.port.onmessage = (event) => this.take(event.data)
  }

  take(message) {
    switch (message.type) {
      case 'play':
        this.queue.push(message.utterance, this.clip(message.samples, message.rate))
        break
      case 'pause':
        this.queue.pause()
        break
      case 'resume':
        this.queue.resume()
        break
      case 'clear':
        this.queue.clear()
        break
      case 'working':
        this.queue.setWorking(message.on === true)
        break
      case 'chime':
        this.queue.playChime()
        break
    }
    // An empty utterance may have finished at once.
    this.report()
  }

  clip(samples, rate) {
    if (!samples || !(rate > 0)) return SILENT_CLIP
    if (rate === sampleRate) return new Clip(samples, rate, sampleRate, null)
    let kernel = this.kernels.get(rate)
    if (!kernel) {
      kernel = new Kernel(rate, sampleRate)
      this.kernels.set(rate, kernel)
    }
    return new Clip(samples, rate, sampleRate, kernel)
  }

  process(_inputs, outputs) {
    const channels = outputs[0]
    if (channels && channels.length > 0) {
      this.queue.fill(channels[0])
      for (let c = 1; c < channels.length; c++) channels[c].set(channels[0])
    }
    this.report()
    return true
  }

  report() {
    if (this.queue.finished.length === 0) return
    this.port.postMessage({ type: 'played', utterances: this.queue.takeFinished() })
  }
}

registerProcessor('jatayu-mic', MicProcessor)
registerProcessor('jatayu-speaker', SpeakerProcessor)
