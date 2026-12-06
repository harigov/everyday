// Writing by voice from an ordinary browser: the page's microphone, on web
// access, for a dictation session that runs on the computer holding the vault
// -- the words heard there, by its speech models and with its word lists.
//
// In the app the native shell holds the microphone and the session crosses
// to the computer over `/v1/dictation` from Rust
// (`jatayu_server::dictation::link_over`). This is that other end, in the
// page, as `web-voice.ts` is for a voice conversation: the same socket and
// protocol (documented at the top of `crates/jatayu-server/src/dictation.rs`),
// the microphone brought down to 16 kHz by the same worklet, and the
// session's events handed on exactly as the app's channel would, so
// `dictation.svelte.ts` cannot tell the two apart.
//
// Microphone only: dictation says nothing aloud, so there is no speaker, and
// it is short (three minutes at most), so the screen is not held awake.

import { VaultError } from './types'
import type { DictationEvent } from './types'
import { audioContextClass, browserCanTalk, microphoneTrouble } from './web-voice'

const WORKLET = '/voice-worklet.js'

/** First byte of a binary frame of microphone audio
 *  (`dictation::TAG_AUDIO`). */
const TAG_AUDIO = 0

const LOST = 'The connection to the computer was lost.'
const UNREACHABLE = 'Could not reach the computer to write by voice.'
const NO_AUDIO = 'This browser could not start its microphone.'
const MIC_STOPPED = 'The microphone stopped.'

/** How long a stop waits for the session to say it has ended before this end
 *  lets go anyway. */
const STOP_GRACE_MS = 4000

const SOCKET_OPEN = 1

/** What the computer says, as text. */
type ServerMessage =
  | { type: 'opened' }
  | { type: 'failed'; code: string; message: string }
  | { type: 'event'; event: DictationEvent }

class BrowserDictation {
  #socket: WebSocket | null = null
  #context: AudioContext | null = null
  #stream: MediaStream | null = null
  #node: AudioWorkletNode | null = null
  #source: MediaStreamAudioSourceNode | null = null
  #opened = false
  #openSent = false
  #audioReady = false
  #over = false
  /** What has been heard, for an end this side has to say itself. */
  #heard = ''
  #grace: ReturnType<typeof setTimeout> | null = null
  #settle: { resolve: () => void; reject: (e: VaultError) => void } | null

  constructor(
    private readonly onEvent: (event: DictationEvent) => void,
    resolve: () => void,
    reject: (e: VaultError) => void,
  ) {
    this.#settle = { resolve, reject }
  }

  /** Begun inside the tap on the microphone button: Safari lets a page
   *  start audio, and ask for the microphone, only from a gesture. */
  start(url: string): void {
    const Context = audioContextClass()
    try {
      if (!Context) throw new Error('no AudioContext')
      this.#context = new Context({ latencyHint: 'interactive' })
    } catch {
      this.#fail(new VaultError('unavailable', NO_AUDIO))
      return
    }
    void this.#context.resume().catch(() => {})
    let socket: WebSocket
    try {
      socket = new WebSocket(url)
    } catch {
      this.#fail(new VaultError('network', UNREACHABLE))
      return
    }
    socket.binaryType = 'arraybuffer'
    socket.onopen = () => this.#sendOpen()
    socket.onmessage = (e: MessageEvent) => {
      if (typeof e.data === 'string') this.#text(e.data)
    }
    socket.onclose = () => this.#closed()
    socket.onerror = () => {}
    this.#socket = socket
    void this.#prepare(this.#context)
  }

  async #prepare(context: AudioContext): Promise<void> {
    const asked = navigator.mediaDevices.getUserMedia({
      audio: {
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
        channelCount: 1,
      },
    })
    const loaded = context.audioWorklet.addModule(WORKLET)
    loaded.catch(() => {})
    let stream: MediaStream
    try {
      stream = await asked
    } catch (e) {
      this.#fail(new VaultError('microphone', microphoneTrouble(e)))
      return
    }
    if (this.#over) {
      for (const track of stream.getTracks()) track.stop()
      return
    }
    this.#stream = stream
    for (const track of stream.getAudioTracks()) {
      track.onended = () => {
        if (this.#opened) this.#send({ type: 'failed', message: MIC_STOPPED })
        else this.#fail(new VaultError('microphone', MIC_STOPPED))
      }
    }
    try {
      await loaded
      if (this.#over) return
      const source = context.createMediaStreamSource(stream)
      this.#source = source
      const node = new AudioWorkletNode(context, 'jatayu-mic', {
        numberOfInputs: 1,
        numberOfOutputs: 1,
        outputChannelCount: [1],
        channelCount: 1,
        channelCountMode: 'explicit',
        channelInterpretation: 'speakers',
      })
      this.#node = node
      node.port.onmessage = (e: MessageEvent) => this.#audio(e.data as ArrayBuffer)
      source.connect(node)
      node.connect(context.destination)
    } catch {
      this.#fail(new VaultError('unavailable', NO_AUDIO))
      return
    }
    this.#audioReady = true
    this.#sendOpen()
  }

  /** `open`, once the socket and the microphone are both ready. */
  #sendOpen(): void {
    if (this.#openSent || !this.#audioReady || this.#over) return
    if (this.#socket?.readyState !== SOCKET_OPEN) return
    this.#openSent = this.#send({ type: 'open' })
  }

  #text(raw: string): void {
    let message: ServerMessage
    try {
      message = JSON.parse(raw) as ServerMessage
    } catch {
      return
    }
    if (message.type === 'opened') {
      this.#opened = true
      this.#settle?.resolve()
      this.#settle = null
    } else if (message.type === 'failed') {
      this.#fail(new VaultError(message.code, message.message))
    } else if (message.type === 'event') {
      const event = message.event
      if (event.type === 'heard') this.#heard = event.text
      this.onEvent(event)
      if (event.type === 'ended') this.#teardown()
    }
  }

  /** A frame from the microphone, tagged as audio, once the session is open. */
  #audio(frame: ArrayBuffer): void {
    if (!this.#opened || this.#over) return
    const socket = this.#socket
    if (socket?.readyState !== SOCKET_OPEN) return
    const tagged = new Uint8Array(frame.byteLength + 1)
    tagged[0] = TAG_AUDIO
    tagged.set(new Uint8Array(frame), 1)
    socket.send(tagged)
  }

  /** Keep the words: the session ends with what it heard. */
  stop(): void {
    this.#ask('stop')
  }

  /** Throw the words away. */
  cancel(): void {
    this.#ask('cancel')
  }

  #ask(type: 'stop' | 'cancel'): void {
    if (this.#over) return
    if (!this.#opened || !this.#send({ type })) {
      this.#endHere(type === 'cancel' ? 'cancelled' : 'stopped', null)
      return
    }
    // The computer answers with `ended`; should it not, let go anyway.
    this.#grace = setTimeout(
      () => this.#endHere(type === 'cancel' ? 'cancelled' : 'stopped', null),
      STOP_GRACE_MS,
    )
  }

  #closed(): void {
    if (this.#over) return
    if (!this.#opened) this.#fail(new VaultError('network', UNREACHABLE))
    else this.#endHere('failed', LOST)
  }

  /** The session over without the computer saying so: said here. */
  #endHere(reason: 'stopped' | 'cancelled' | 'failed', error: string | null): void {
    if (this.#over) return
    const text = reason === 'cancelled' ? '' : this.#heard
    this.onEvent({ type: 'ended', reason, text, error })
    this.#teardown()
  }

  #fail(error: VaultError): void {
    if (this.#settle) {
      this.#settle.reject(error)
      this.#settle = null
      this.#teardown()
    } else {
      this.#endHere('failed', error.message)
    }
  }

  #send(message: Record<string, unknown>): boolean {
    const socket = this.#socket
    if (socket?.readyState !== SOCKET_OPEN) return false
    socket.send(JSON.stringify(message))
    return true
  }

  #teardown(): void {
    if (this.#over) return
    this.#over = true
    if (this.#grace) clearTimeout(this.#grace)
    for (const track of this.#stream?.getTracks() ?? []) track.stop()
    try {
      this.#source?.disconnect()
      this.#node?.disconnect()
    } catch {
      // Already let go of.
    }
    void this.#context?.close().catch(() => {})
    const socket = this.#socket
    if (socket && socket.readyState <= SOCKET_OPEN) socket.close()
    if (current === this) current = null
  }
}

let current: BrowserDictation | null = null

/**
 * Start dictating into the computer at `url`, hearing its events through
 * `onEvent`; resolves once the session is open. Rejects with a `VaultError`:
 * `microphone`, the computer's own code, `network`, `busy`, `unavailable`.
 * Call it straight from the tap that asks for it.
 */
export function openBrowserDictation(
  url: string,
  onEvent: (event: DictationEvent) => void,
): Promise<void> {
  return new Promise<void>((resolve, reject) => {
    if (current) {
      reject(new VaultError('busy', 'Already writing by voice.'))
      return
    }
    if (!browserCanTalk()) {
      reject(new VaultError('unavailable', 'This browser cannot use the microphone here.'))
      return
    }
    const session = new BrowserDictation(onEvent, resolve, reject)
    current = session
    session.start(url)
  })
}

export async function stopBrowserDictation(): Promise<void> {
  current?.stop()
}

export async function cancelBrowserDictation(): Promise<void> {
  current?.cancel()
}
