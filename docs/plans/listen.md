# Listening and dictating

Three features on the speech layers in `docs/plans/voice.md`:

- **Listen to an email.** A button beside Summarise: the model writes a spoken
  briefing of the thread and the voice reads it.
- **Write an email by voice.** A microphone beside "Write with AI": what is said
  becomes the instruction the model writes the email from, as Superhuman does.
- **Listen to an article.** The main button in the Feed's story view: the
  article is read as written, and the model is asked only for what cannot be
  -- its tables, code and formulas.

## Decisions

- **One player for everything read aloud.** `speech::listen` is a session like
  the voice conversation's, without a microphone: text in, audio and events out,
  with pause, back and forward a sentence, speed and stop. The desktop's speakers
  are its first transport. The player sits in the top bar, so it keeps playing
  while you move between apps. One thing plays at a time.
- **Speech starts before the writing ends.** The model's reply is streamed
  (`textstream::stream_text`) and cut into sentences as it arrives, so the first
  sentence plays while the rest is being written.
- **Every sentence is kept** for the session, so going back, going forward and
  changing speed never ask the model again. A change of speed builds the voice
  again (`Service::speech_synthesiser_at`) and starts from the sentence playing.
- **A mail briefing scales with the thread**, from about 12 seconds for one short
  message to under a minute at most (it was 20 to 90 seconds, which ran longer
  than people needed). Your own messages are headed "you wrote", so the briefing
  never tells you somebody else asked what you asked. It is gated as summaries are
  (`MailAiFeature::Summaries`): the same mail goes to the same model. A newsletter
  in the Feed is mail too, and is gated the same way.
- **An article is read as written; the model only fills in what cannot be**
  (owner, 5 Dec 2026, replacing a model pass over the whole article). Each
  paragraph is looked at on its own (`news::listen::needs_model`): prose,
  headings and lists go to the voice as they are (`speech::text::speakable`
  takes off what a voice should not say), so reading starts at once and an
  article that is all prose costs nothing. A table or a block of code is found
  in the HTML before it is flattened (`marked`), where it still has its shape;
  a formula, or a line thick with symbols or figures, by its characters. Only
  those go to the model, a few paragraphs before the reading reaches them, with
  the paragraphs either side as context, and what it writes is kept while the
  vault is open (`Rewrites`). With no model to be had, a table is read cell by
  cell and code is left out. A newsletter's furniture -- "view in browser",
  unsubscribe lines, sponsor lines -- is left out by phrase, which the old
  model pass used to do. There is one Listen button; "Read as written" is gone.
- **Save as audio is the rare case** and lives in the story's menu (the quiet
  end of the toolbar on a desktop); Listen is the button where it was.
- **Dictation ends on Stop, after 15 seconds of quiet, or after three minutes.**
  Both limits are counted in audio, not wall-clock time.
- **A spoken instruction is not a typed one.** `draft_with_ai` takes
  `spoken: true` and tells the model the words were transcribed by machine:
  ignore filler and false starts, let a self-correction win, prefer the spelling
  of names in the thread, and keep the person's own wording when they dictated the
  message itself.
- **One microphone, one speaker.** Dictation, voice mode and meeting recording
  refuse each other. Listening refuses to start during voice mode, and voice mode
  and dictation stop any listening first.
- **Web access too** (5 Dec 2026). A browser reads aloud through its media
  player, as an Ogg Opus file the server makes as it goes
  (`jatayu_server::listen_stream`, `GET /v1/listen/audio`): a phone keeps a
  media element playing with its screen locked, with the lock screen's
  controls and the sleep timer, where it stops the page's own audio. A place
  in a reading is a sentence -- the same text always gives the same sentences
  -- so back, forward and picking up after a dropped connection are a new
  stream `from` a sentence, and `GET /v1/listen/timeline` says where each
  sentence of a stream began. That holds for what the model wrote too: a
  reply is written to its end and kept even when the reading that asked for
  it is skipped away from, a second reading waits on it, and a failure is
  kept as "read as written" (`Rewrites`). A browser reads a media file
  megabytes ahead, so the page reports where it is and whether it plays
  (`timeline?at=…&playing=…`), and a sentence is sent only while it begins
  no more than a minute past the listener -- a pause stops the voice, and the
  model, a minute on. A stream cut short breaks off with an error, so the
  player picks it up rather than taking it as heard. Writing by voice works
  in a browser too, over `/v1/dictation` from the page's microphone
  (`web-dictation.ts`).
- **Before then: this computer only.** Like voice mode, a window on a remote vault and the web
  interface have neither listening nor dictation.
- **Nothing is kept.** Audio is played or transcribed and dropped. The briefing
  text is cached in memory per thread, as summaries are, and what the model
  wrote for an article's tables and code likewise, until the vault locks. A
  browser's stream timeline holds sentence numbers and times, not text.
- **Later:** highlighting the paragraph being read in the article, and clicking a
  paragraph to start there. Every sentence already carries its paragraph (`part`).

## From the assistant

The assistant reaches both through the same code (Nov 19 2026):
`summarize_thread` gives it the Mail app's own summary of a thread or a
newsletter (the spoken briefing above, in a spoken turn), and `read_aloud`, in a
spoken turn, has the voice session read a newsletter, an email (its newest
message, `news::listen::open_message`) or a Feed article in full after the
reply, prepared exactly as the player prepares it (`Service::read_aloud_text`).
See `voice.md`, item 11.

## The layers

| Where | What |
|---|---|
| `jatayu_service::speech::listen` | The session: `Piece` stream → `SentenceSplitter` → `speakable` → `Narrator` → `ListenOutput::Play` |
| `jatayu_service::speech::dictate` | The session: microphone → `LiveTranscription` (`Tuning::DICTATION`) → words so far, with the silence and time limits |
| `jatayu_service::textstream` | A model's plain-text reply, streamed |
| `jatayu_service::listen` | `ListenSource` and `Service::listen_open`: picks the text, builds the voice, starts the session |
| `jatayu_service::mailai::listen_pieces` | The spoken briefing of a thread |
| `jatayu_service::news::listen::open` | An article read as written, its tables and code put into words |
| `jatayu_service::mailwrite::draft_with_ai` | `spoken` instructions |
| `jatayu-app` `listen`, `dictation` | The transports: an `AudioEngine` with only the speaker, or only the microphone |
| `ui` `listen.svelte.ts`, `dictation.svelte.ts` | The stores; `ListenPlayer.svelte` in the top bar |

## The desktop commands

By name, like `voice_start`: they are the speakers' and the microphone's, not the
vault's.

- `listen_start { source, speed, channel }`, then `listen_pause`, `listen_resume`,
  `listen_skip { by }`, `listen_speed { speed }` and `listen_stop`.
- `dictation_start { channel }`, then `dictation_stop` (keep the words) and
  `dictation_cancel` (throw them away).
