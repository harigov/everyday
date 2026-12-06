// Talking to the assistant from an ordinary browser: a phone's or a laptop's
// microphone and speaker, on web access, for a voice session that runs on the
// computer holding the vault.
//
// In the app the native shell owns both, and the session crosses to the
// computer over `/v1/voice` from Rust (`jatayu_server::voice::link_over`).
// A browser has no shell, so this module is that other end, in the page: it
// opens the same socket, speaks the same protocol (documented at the top of
// `crates/jatayu-server/src/voice.rs`), sends what the microphone hears and
// plays what comes back, and hands the session's events to whoever opened it
// exactly as the app's channel would. `voice.svelte.ts` cannot tell the two
// apart, which is the point.
//
// The audio work is on the browser's audio thread, in `public/voice-worklet.js`:
// the microphone brought down to 16 kHz there, and the desktop's playback
// queue ported there, so pausing, clearing and the order utterances are
// reported played in follow the same rules as on the desktop. This side only
// moves frames between the socket and the two worklets, and keeps the
// session's life: open, the end, and letting go of everything exactly once.
//
// Two AudioContexts, not one: a context for the microphone and one for the
// speaker, so that nothing done to playback can ever stop the microphone.
// Echo is the browser's to cancel (`echoCancellation`), which on a phone is
// the platform's own canceller and hears everything the page plays.

import { VaultError } from './types'
import type { VoiceEvent } from './types'

/** The worklet, from `public/`. Fetched by address: the page's policy
 *  refuses a worklet from a blob: URL. */
const WORKLET = '/voice-worklet.js'

/** The socket went without the session saying it had ended. */
const LOST = 'The connection to the computer was lost.'

/** The browser stopped the microphone mid-conversation -- the phone locked,
 *  another app took it -- and the session was ended for it. */
const MIC_STOPPED = 'The microphone stopped.'

/** The browser would not give this page its audio: no context, a worklet
 *  that would not load. */
const NO_AUDIO = 'This browser could not start its audio for a voice conversation.'

/** The socket closed before the session had opened. */
const UNREACHABLE = 'Could not reach the computer for a voice conversation.'

/** How long a stop waits for the session to say it has ended before this end
 *  lets go anyway. The computer answers within moments; this is for one that
 *  went quiet without the socket closing. */
const STOP_GRACE_MS = 4000

/**
 * How much microphone audio may wait unsent in the socket before the
 * connection is taken for gone: 20 seconds' worth. A browser cannot see the
 * computer's pings, so a link that died without a word -- Wi-Fi gone, the
 * computer asleep -- shows only as audio piling up behind it; and a link that
 * slow could not hold a conversation anyway.
 */
const STALLED_BYTES = 20 * 16000 * 2

/** `WebSocket.CONNECTING` and `WebSocket.OPEN`, without reaching for the
 *  class's statics. */
const SOCKET_CONNECTING = 0
const SOCKET_OPEN = 1

/** A play frame's fixed part: utterance (u64 LE), then sample rate (u32 LE). */
const PLAY_HEADER = 12

// ── The pure parts ───────────────────────────────────────────────────────

/** Audio to play, as the computer sends it (`crate::frames::play_frame`). */
export interface PlayFrame {
  utterance: number
  sampleRate: number
  samples: Int16Array
}

/**
 * A binary frame from the computer: utterance (u64 LE), sample rate (u32
 * LE), then little-endian 16-bit samples, a stray odd byte dropped. `null`
 * for something too short to be one. The samples are copied out byte by byte
 * so their order does not depend on the machine's, into a buffer of their own
 * that can be handed to the worklet.
 *
 * Utterances are counted from one by the session, so the u64 is always a
 * safe integer in practice; it becomes a number because that is what JSON
 * sends back in `played`.
 */
export function parsePlayFrame(data: ArrayBuffer): PlayFrame | null {
  if (data.byteLength < PLAY_HEADER) return null
  const view = new DataView(data)
  const utterance = Number(view.getBigUint64(0, true))
  const sampleRate = view.getUint32(8, true)
  const count = Math.floor((data.byteLength - PLAY_HEADER) / 2)
  const samples = new Int16Array(count)
  for (let i = 0; i < count; i++) samples[i] = view.getInt16(PLAY_HEADER + i * 2, true)
  return { utterance, sampleRate, samples }
}

/** What the computer says, as text (`ServerMessage` in `voice.rs`). */
export type ServerMessage =
  | { type: 'opened' }
  | { type: 'failed'; code: string; message: string }
  | { type: 'pause' }
  | { type: 'resume' }
  | { type: 'clear' }
  | { type: 'working'; on: boolean }
  | { type: 'chime' }
  | { type: 'event'; event: VoiceEvent }
  | { type: 'typeText'; id: number; text: string }
  | { type: 'selectedText'; id: number }

/** A text frame as a message, or `null` for one that is not JSON with a
 *  `type` -- dropped, as the Rust client drops what it cannot read. */
export function readServerMessage(raw: string): ServerMessage | null {
  let value: unknown
  try {
    value = JSON.parse(raw)
  } catch {
    return null
  }
  if (typeof value !== 'object' || value === null) return null
  if (typeof (value as { type?: unknown }).type !== 'string') return null
  return value as ServerMessage
}

/**
 * The answer to the computer asking this device's keyboard to type or to
 * read a selection: always no. Those come only to a session that offered to
 * type, which a browser never does; but one that came anyway is answered at
 * once, so the session there is not left waiting for its timeout.
 */
export function refuseRequest(message: ServerMessage): Record<string, unknown> | null {
  switch (message.type) {
    case 'typeText':
      return { type: 'typeResult', id: message.id, error: 'This device cannot type.' }
    case 'selectedText':
      return {
        type: 'selectionResult',
        id: message.id,
        error: 'This device cannot read a selection.',
      }
    default:
      return null
  }
}

/** Why the microphone could not be had, in words for the person, from the
 *  error `getUserMedia` rejected with. Refused is by far the likeliest, and
 *  is also what anything unrecognised is taken for. */
export function microphoneTrouble(error: unknown): string {
  const name =
    typeof error === 'object' && error !== null && 'name' in error ? String(error.name) : ''
  switch (name) {
    case 'NotFoundError':
    case 'OverconstrainedError':
      return 'No microphone was found. Connect one and try again.'
    case 'NotReadableError':
    case 'AbortError':
      return 'The microphone could not be opened. Another app may be using it; close that and try again.'
    default:
      return (
        'Jatayu needs the microphone to hear you. Allow the microphone for this site when ' +
        "the browser asks, or in the browser's settings for it, and try again."
      )
  }
}

/** The browser's AudioContext, under the name older Safari gave it. */
export function audioContextClass(): typeof AudioContext | undefined {
  if (typeof window === 'undefined') return undefined
  // Read off `window`, where a browser without it has nothing, rather than
  // named outright, which would throw.
  const w = window as unknown as {
    AudioContext?: typeof AudioContext
    webkitAudioContext?: typeof AudioContext
  }
  return w.AudioContext ?? w.webkitAudioContext
}

/** Whether this browser can hold a voice session at all: a secure context
 *  with navigator.mediaDevices.getUserMedia, AudioContext with audioWorklet,
 *  and WebSocket. */
export function browserCanTalk(): boolean {
  if (typeof window === 'undefined' || !window.isSecureContext) return false
  if (typeof navigator === 'undefined') return false
  const media = (navigator as Partial<Navigator>).mediaDevices
  if (typeof media?.getUserMedia !== 'function') return false
  const Context = audioContextClass()
  if (!Context || !('audioWorklet' in Context.prototype)) return false
  if (typeof AudioWorkletNode === 'undefined') return false
  return typeof WebSocket === 'function'
}

// ── The session ──────────────────────────────────────────────────────────

/** Before the computer has said `opened`; after it; and let go of. */
type Phase = 'opening' | 'open' | 'over'

/** Why this end asked the session to stop: the person did, or the browser
 *  stopped the microphone. `null` while nobody has. */
type Ending = 'asked' | 'microphone' | null

/** What the speaker worklet tells this side. */
interface SpeakerReport {
  type: 'played'
  utterances: number[]
}

/** The one session there can be. */
let current: BrowserVoice | null = null

/** How long audio warmed by a tap waits for the session it is for. */
const WARM_FOR_MS = 20_000

/** Audio made and started inside a tap, for a session that opens a moment
 *  later -- see `warmBrowserVoiceAudio`. */
let warmed: {
  mic: AudioContext
  speaker: AudioContext
  timer: ReturnType<typeof setTimeout>
} | null = null

/** The warmed audio, if there is any: the session's to keep from now. */
function takeWarmed(): { mic: AudioContext; speaker: AudioContext } | null {
  if (!warmed) return null
  const { mic, speaker, timer } = warmed
  clearTimeout(timer)
  warmed = null
  return { mic, speaker }
}

/**
 * Make and start both audio contexts now, inside the tap that leads to a
 * session, for `openBrowserVoice` to take when it is called a few round trips
 * later -- Answer on a call card first asks the computer to pick up and
 * opens the conversation, by which time Safari no longer counts the tap, and
 * contexts made then would stay silent. Let go of after `WARM_FOR_MS` if no
 * session takes them. Nothing when a session runs or this browser has no
 * audio.
 */
export function warmBrowserVoiceAudio(): void {
  if (current || warmed) return
  const Context = audioContextClass()
  if (!Context) return
  let mic: AudioContext
  let speaker: AudioContext
  try {
    mic = new Context({ latencyHint: 'interactive' })
    speaker = new Context({ latencyHint: 'interactive' })
  } catch {
    return
  }
  void mic.resume().catch(() => {})
  void speaker.resume().catch(() => {})
  const timer = setTimeout(() => {
    const unused = takeWarmed()
    void unused?.mic.close().catch(() => {})
    void unused?.speaker.close().catch(() => {})
  }, WARM_FOR_MS)
  warmed = { mic, speaker, timer }
}

class BrowserVoice {
  #phase: Phase = 'opening'
  #ending: Ending = null
  #muted = false
  /** `open` has gone: from here on the socket is the session's, and muted,
   *  screen and stop go to it. Until then they are remembered. */
  #openSent = false
  /** The microphone and both worklets are ready. */
  #audioReady = false
  #onScreen: unknown

  #socket: WebSocket | null = null
  #micContext: AudioContext | null = null
  #speakerContext: AudioContext | null = null
  #stream: MediaStream | null = null
  #source: MediaStreamAudioSourceNode | null = null
  #micNode: AudioWorkletNode | null = null
  #speakerNode: AudioWorkletNode | null = null
  #wakeLock: WakeLockSentinel | null = null
  #askingWake = false
  #grace: ReturnType<typeof setTimeout> | null = null

  readonly #conversationId: string
  readonly #onEvent: (event: VoiceEvent) => void
  /** The open's promise, until it is settled. */
  #settle: { resolve: () => void; reject: (error: VaultError) => void } | null

  constructor(
    conversationId: string,
    onScreen: unknown,
    onEvent: (event: VoiceEvent) => void,
    resolve: () => void,
    reject: (error: VaultError) => void,
  ) {
    this.#conversationId = conversationId
    this.#onScreen = onScreen
    this.#onEvent = onEvent
    this.#settle = { resolve, reject }
  }

  /** Whether it has been let go of. A getter rather than `#phase` read
   *  outright, for the checks after an `await`: TypeScript carries what it
   *  knew of `#phase` before the `await` across it, and would call them
   *  impossible -- but a stop or a failure can land while it waits. */
  get #over(): boolean {
    return this.#phase === 'over'
  }

  /**
   * Everything up to `open`, begun synchronously: this runs inside the tap on
   * the microphone button, and Safari lets an AudioContext start -- and
   * plays anything at all -- only from inside a gesture. So both contexts are
   * made and resumed, and the microphone asked for, before anything is
   * awaited. The socket connects meanwhile; `open` goes once both it and the
   * audio are ready, so the session never starts on a microphone that is
   * then refused.
   */
  start(url: string): void {
    const Context = audioContextClass()
    const warmed = takeWarmed()
    try {
      if (warmed) {
        this.#micContext = warmed.mic
        this.#speakerContext = warmed.speaker
      } else {
        if (!Context) throw new Error('no AudioContext')
        this.#micContext = new Context({ latencyHint: 'interactive' })
        this.#speakerContext = new Context({ latencyHint: 'interactive' })
      }
    } catch {
      this.#failOpen(new VaultError('unavailable', NO_AUDIO))
      return
    }
    void this.#micContext.resume().catch(() => {})
    void this.#speakerContext.resume().catch(() => {})
    void this.#holdScreen()
    document.addEventListener('visibilitychange', this.#onVisibility)

    let socket: WebSocket
    try {
      socket = new WebSocket(url)
    } catch {
      this.#failOpen(new VaultError('network', UNREACHABLE))
      return
    }
    socket.binaryType = 'arraybuffer'
    socket.onopen = () => this.#sendOpen()
    socket.onmessage = (event: MessageEvent) => this.#receive(event.data)
    socket.onclose = () => this.#socketClosed()
    // A close always follows an error, and says everything the error would.
    socket.onerror = () => {}
    this.#socket = socket

    void this.#prepareAudio(this.#micContext, this.#speakerContext)
  }

  /** The microphone and both worklets. Called from `start`, so its first
   *  steps -- asking for the microphone, fetching the worklet -- run inside
   *  the gesture too. */
  async #prepareAudio(micContext: AudioContext, speakerContext: AudioContext): Promise<void> {
    const asked = navigator.mediaDevices.getUserMedia({
      audio: {
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
        channelCount: 1,
      },
    })
    const loaded = Promise.all([
      micContext.audioWorklet.addModule(WORKLET),
      speakerContext.audioWorklet.addModule(WORKLET),
    ])
    // Awaited only after the microphone; a failure meanwhile is not an
    // unhandled one.
    loaded.catch(() => {})

    let stream: MediaStream
    try {
      stream = await asked
    } catch (e) {
      this.#failOpen(new VaultError('microphone', microphoneTrouble(e)))
      return
    }
    if (this.#over) {
      // Stopped, or failed, while the browser was asking.
      for (const track of stream.getTracks()) track.stop()
      return
    }
    this.#stream = stream
    for (const track of stream.getAudioTracks()) track.onended = this.#microphoneEnded

    try {
      await loaded
    } catch {
      this.#failOpen(new VaultError('unavailable', NO_AUDIO))
      return
    }
    if (this.#over) return

    try {
      this.#connect(micContext, speakerContext, stream)
    } catch {
      // A worklet that loaded without registering its processors, or a
      // browser that will not make the nodes: the same as one that would
      // not load.
      this.#failOpen(new VaultError('unavailable', NO_AUDIO))
      return
    }
    this.#audioReady = true
    this.#sendOpen()
  }

  /** The microphone into its worklet, and the speaker's worklet out to the
   *  speakers. Each node is kept as it is made, so that one failing part-way
   *  leaves the rest for the teardown to let go of. */
  #connect(micContext: AudioContext, speakerContext: AudioContext, stream: MediaStream): void {
    const source = micContext.createMediaStreamSource(stream)
    this.#source = source
    const micNode = new AudioWorkletNode(micContext, 'jatayu-mic', {
      numberOfInputs: 1,
      numberOfOutputs: 1,
      outputChannelCount: [1],
      // Mono, downmixed by the browser, whatever the microphone gives.
      channelCount: 1,
      channelCountMode: 'explicit',
      channelInterpretation: 'speakers',
    })
    this.#micNode = micNode
    micNode.port.onmessage = (event: MessageEvent) => this.#microphone(event.data as ArrayBuffer)
    source.connect(micNode)
    // Its output is silence; connected only so every browser pulls the node
    // and its `process` runs.
    micNode.connect(micContext.destination)

    const speakerNode = new AudioWorkletNode(speakerContext, 'jatayu-speaker', {
      numberOfInputs: 0,
      numberOfOutputs: 1,
      outputChannelCount: [1],
    })
    this.#speakerNode = speakerNode
    speakerNode.port.onmessage = (event: MessageEvent) => this.#played(event.data as SpeakerReport)
    speakerNode.connect(speakerContext.destination)
  }

  /** `open`, once the socket and the audio are both ready; then whatever was
   *  set while waiting that `open` does not carry. */
  #sendOpen(): void {
    if (this.#phase !== 'opening' || this.#openSent || !this.#audioReady) return
    if (this.#socket?.readyState !== SOCKET_OPEN) return
    this.#openSent = this.#send({
      type: 'open',
      conversationId: this.#conversationId,
      onScreen: this.#onScreen ?? null,
    })
    if (this.#openSent && this.#muted) this.#send({ type: 'muted', muted: true })
  }

  #receive(data: unknown): void {
    if (this.#phase === 'over') return
    if (typeof data === 'string') this.#text(data)
    else if (data instanceof ArrayBuffer) this.#audio(data)
  }

  #text(raw: string): void {
    const message = readServerMessage(raw)
    if (!message) return
    switch (message.type) {
      case 'opened':
        if (this.#phase !== 'opening') return
        this.#phase = 'open'
        this.#settle?.resolve()
        this.#settle = null
        return
      case 'failed':
        // Only ever instead of `opened`; after it, it is an end like any.
        if (this.#phase === 'opening') this.#failOpen(new VaultError(message.code, message.message))
        else this.#end(message.message)
        return
      case 'pause':
      case 'resume':
      case 'clear':
      case 'chime':
        this.#toSpeaker({ type: message.type })
        return
      case 'working':
        this.#toSpeaker({ type: 'working', on: message.on === true })
        return
      case 'event':
        if (message.event.type === 'ended') {
          // A session stopped for the microphone ended for it, unless it
          // says it ended for something else.
          const fallback = this.#ending === 'microphone' ? MIC_STOPPED : null
          this.#end(message.event.error ?? fallback)
        } else {
          this.#emit(message.event)
        }
        return
      case 'typeText':
      case 'selectedText': {
        const answer = refuseRequest(message)
        if (answer) this.#send(answer)
        return
      }
    }
  }

  #audio(data: ArrayBuffer): void {
    const frame = parsePlayFrame(data)
    if (!frame) return
    this.#toSpeaker(
      { type: 'play', utterance: frame.utterance, rate: frame.sampleRate, samples: frame.samples },
      [frame.samples.buffer],
    )
  }

  /** Tell the speaker worklet. Its context is nudged awake first if
   *  something suspended it -- an iPhone does, for a call or a while hidden
   *  -- so what is said is heard. */
  #toSpeaker(message: Record<string, unknown>, transfer: Transferable[] = []): void {
    const context = this.#speakerContext
    if (context?.state === 'suspended') void context.resume().catch(() => {})
    this.#speakerNode?.port.postMessage(message, transfer)
  }

  /** A frame of the microphone from its worklet. Sent only while the session
   *  is open, not muted and not being stopped: while muted, nothing at all. */
  #microphone(frame: ArrayBuffer): void {
    if (this.#phase !== 'open' || this.#muted || this.#ending !== null) return
    const socket = this.#socket
    if (socket?.readyState !== SOCKET_OPEN) return
    socket.send(frame)
    if (socket.bufferedAmount > STALLED_BYTES) this.#end(LOST)
  }

  /** Utterances the speaker has played to their last sample. */
  #played(report: SpeakerReport): void {
    if (this.#phase === 'over' || report.type !== 'played') return
    for (const utterance of report.utterances) this.#send({ type: 'played', utterance })
  }

  #socketClosed(): void {
    if (this.#phase === 'over') return
    if (this.#phase === 'opening' && this.#ending === null) {
      this.#failOpen(new VaultError('network', UNREACHABLE))
      return
    }
    this.#end(this.#endedWithout())
  }

  /** Why it ended when the session never said: nothing, if the person asked
   *  for it to; the microphone, if that is why it was stopped; otherwise the
   *  connection. */
  #endedWithout(): string | null {
    switch (this.#ending) {
      case 'asked':
        return null
      case 'microphone':
        return MIC_STOPPED
      case null:
        return LOST
    }
  }

  /** The browser ended the microphone's track. Not fought: the session is
   *  stopped, and says why. */
  #microphoneEnded = (): void => {
    if (this.#phase === 'over') return
    if (this.#phase === 'opening') {
      this.#failOpen(new VaultError('microphone', MIC_STOPPED))
      return
    }
    this.#ending ??= 'microphone'
    this.stop()
  }

  /** Ask the session to end. The microphone is let go of at once -- nothing
   *  it hears now is wanted, and the browser's recording light should go out
   *  when the person asks -- and everything else when the session says it
   *  has ended, or the socket goes, or after `STOP_GRACE_MS`. */
  stop(): void {
    if (this.#phase === 'over') return
    this.#ending ??= 'asked'
    this.#releaseMicrophone()
    if (this.#grace !== null) return
    if (!this.#openSent) {
      // Nothing is running on the computer yet, so there is nobody to ask.
      this.#end(this.#endedWithout())
      return
    }
    if (!this.#send({ type: 'stop' })) {
      this.#end(this.#endedWithout())
      return
    }
    this.#grace = setTimeout(() => this.#end(this.#endedWithout()), STOP_GRACE_MS)
  }

  setMuted(muted: boolean): void {
    if (this.#phase === 'over') return
    this.#muted = muted
    if (this.#openSent) this.#send({ type: 'muted', muted })
  }

  setScreen(onScreen: unknown): void {
    if (this.#phase === 'over') return
    this.#onScreen = onScreen
    // Before `open`, it goes in `open`.
    if (this.#openSent) this.#send({ type: 'screen', onScreen: onScreen ?? null })
  }

  /** The open failed: everything let go of, and the open's promise rejected.
   *  No events: the caller has not been told the session began. */
  #failOpen(error: VaultError): void {
    if (this.#phase === 'open') {
      this.#end(error.message)
      return
    }
    if (this.#phase === 'over') return
    const settle = this.#settle
    this.#teardown()
    settle?.reject(error)
  }

  /**
   * The session is over: everything let go of, then `ended`, the last event
   * there will be. Let go of first, so that whoever hears `ended` may start
   * another at once.
   *
   * A session stopped before the computer had opened it never reached
   * `opened`; its open resolves here instead, and `ended` follows a turn
   * later, so the caller is told the same thing in the same order as for any
   * other session: it began, and it ended.
   */
  #end(error: string | null): void {
    if (this.#phase === 'over') return
    const opening = this.#phase === 'opening'
    const settle = this.#settle
    this.#teardown()
    const ended: VoiceEvent = { type: 'ended', error }
    if (opening) {
      settle?.resolve()
      setTimeout(() => this.#emit(ended), 0)
    } else {
      this.#emit(ended)
    }
  }

  #emit(event: VoiceEvent): void {
    try {
      this.#onEvent(event)
    } catch (e) {
      console.error('voice: a listener threw', e)
    }
  }

  #send(message: Record<string, unknown>): boolean {
    const socket = this.#socket
    if (socket?.readyState !== SOCKET_OPEN) return false
    socket.send(JSON.stringify(message))
    return true
  }

  /** The tracks stopped, the worklet disconnected, its context closed. Safe
   *  to call any number of times. */
  #releaseMicrophone(): void {
    if (this.#stream) {
      for (const track of this.#stream.getTracks()) {
        track.onended = null
        track.stop()
      }
      this.#stream = null
    }
    if (this.#micNode) {
      this.#micNode.port.onmessage = null
      this.#micNode.disconnect()
      this.#micNode = null
    }
    if (this.#source) {
      this.#source.disconnect()
      this.#source = null
    }
    if (this.#micContext) {
      void this.#micContext.close().catch(() => {})
      this.#micContext = null
    }
  }

  /** Let go of everything, once: the microphone, the speaker and its
   *  context, the socket, the screen. */
  #teardown(): void {
    if (this.#phase === 'over') return
    this.#phase = 'over'
    this.#settle = null
    if (current === this) current = null
    if (this.#grace !== null) clearTimeout(this.#grace)
    this.#grace = null
    document.removeEventListener('visibilitychange', this.#onVisibility)

    this.#releaseMicrophone()
    if (this.#speakerNode) {
      this.#speakerNode.port.onmessage = null
      this.#speakerNode.disconnect()
      this.#speakerNode = null
    }
    if (this.#speakerContext) {
      void this.#speakerContext.close().catch(() => {})
      this.#speakerContext = null
    }

    const socket = this.#socket
    if (socket) {
      socket.onopen = null
      socket.onmessage = null
      socket.onclose = null
      socket.onerror = null
      if (socket.readyState === SOCKET_CONNECTING || socket.readyState === SOCKET_OPEN) {
        socket.close(1000)
      }
      this.#socket = null
    }

    if (this.#wakeLock) {
      void this.#wakeLock.release().catch(() => {})
      this.#wakeLock = null
    }
  }

  /**
   * Keep the screen on for the conversation: a phone that dims and locks
   * mid-sentence stops the microphone with it. Not every browser has a wake
   * lock, and one that has may refuse it (battery saver); the conversation
   * goes on regardless. The browser lets go of it whenever the page is
   * hidden, so it is asked for again each time the page is back.
   */
  async #holdScreen(): Promise<void> {
    if (this.#phase === 'over' || this.#wakeLock || this.#askingWake) return
    const wake = (navigator as Partial<Navigator>).wakeLock
    if (!wake || document.visibilityState !== 'visible') return
    this.#askingWake = true
    try {
      const lock = await wake.request('screen')
      if (this.#over) {
        void lock.release().catch(() => {})
        return
      }
      this.#wakeLock = lock
      lock.addEventListener('release', () => {
        if (this.#wakeLock === lock) this.#wakeLock = null
      })
    } catch {
      // Refused; the conversation does not depend on it.
    } finally {
      this.#askingWake = false
    }
  }

  /** Back on screen: the wake lock again, and the contexts woken if the
   *  browser suspended them while the page was hidden. */
  #onVisibility = (): void => {
    if (this.#phase === 'over' || document.visibilityState !== 'visible') return
    void this.#holdScreen()
    for (const context of [this.#micContext, this.#speakerContext]) {
      if (context && context.state !== 'running' && context.state !== 'closed') {
        void context.resume().catch(() => {})
      }
    }
  }
}

// ── The API ──────────────────────────────────────────────────────────────

/**
 * Open a session. `url` is the full wss:// address to connect to.
 * `onScreen` goes as `open`'s `onScreen`. Resolves once the computer says
 * `opened`; after that everything arrives through `onEvent`, and the last
 * event is always `ended`.
 *
 * Rejects with a `VaultError`: `microphone` when the microphone is refused
 * or stops before the session opens, the computer's own code when it says
 * `failed`, `network` when the socket fails or closes first, `busy` while
 * another session runs, `unavailable` when this browser cannot do it at all.
 *
 * Call it straight from the tap that asks for it: see `BrowserVoice.start`.
 */
export function openBrowserVoice(
  url: string,
  conversationId: string,
  onScreen: unknown,
  onEvent: (event: VoiceEvent) => void,
): Promise<void> {
  return new Promise<void>((resolve, reject) => {
    if (current) {
      reject(new VaultError('busy', 'A voice conversation is already under way.'))
      return
    }
    if (!browserCanTalk()) {
      reject(new VaultError('unavailable', 'This browser cannot hold a voice conversation.'))
      return
    }
    const session = new BrowserVoice(conversationId, onScreen, onEvent, resolve, reject)
    current = session
    session.start(url)
  })
}

/** Ask the session to end; resolves at once. Its `ended` follows through
 *  `onEvent` -- from the computer, or from here if the socket is already
 *  gone -- and everything it held is let go of. */
export async function stopBrowserVoice(): Promise<void> {
  current?.stop()
}

/** Mute or unmute: while muted no microphone audio is sent at all. */
export function setBrowserVoiceMuted(muted: boolean): void {
  current?.setMuted(muted)
}

/** Tell the session what is on screen now. Nothing without a session. */
export function setBrowserVoiceScreen(onScreen: unknown): void {
  current?.setScreen(onScreen)
}

/** Whether a session is running, or starting. */
export function browserVoiceActive(): boolean {
  return current !== null
}
