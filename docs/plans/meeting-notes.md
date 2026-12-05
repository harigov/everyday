# Meeting notes that take themselves

> **Delivered**, through Phase 7. Read this for the reasoning; read the
> commits for what was done. Ten things went differently from the plan
> below, or were settled where the plan was silent rather than said outright,
> each for a reason worth keeping:
>
> - **The offer is a first-class event, not a notification with extra
>   fields.** `MeetingOffer` sits beside `Notification`/`Change`/the
>   lock-state trio on `EventSink`, with its own `Outgoing::MeetingOffer`
>   variant on the SSE wire — because "take notes for this call?" is a
>   decision with three answers, and a remote client needs to be able to ask
>   it the same way the desktop shell does, not just be told a recording
>   already started.
> - **Who said what is not persisted between the identifying and the
>   writing stage.** A `Transcript` needs a `NoteId` to be indexed against,
>   and that id does not exist until the note is written — so nothing is
>   stored in between, and `recording.partial` is left exactly as
>   transcribing left it until `Done`. The identifying stage's answer is kept
>   in memory (`drivers::Found`) for the writing stage that follows it in the
>   same pass; only a pass that resumes at `Summarising`, after a crash or a
>   lock, runs `identify_stage` again. (Until Nov 2026 it always ran twice:
>   a second speaker embedding for every turn of every call.)
> - **A chunk is transcribed early, while the call is still going, when that
>   costs the call nothing it needs.** Always for a remote backend; for our
>   own local model only with eight physical cores or more
>   (`drivers::transcribes_live`), since local transcription is CPU the call,
>   the capture and VAD need too. A speech server on loopback waits for the
>   end of the call: its threads and its speed are not ours to know. Until
>   Nov 2026 a local model always waited for the end of the call, and an
>   hour's meeting then took ten minutes to become a note. The chunk is
>   transcribed either way — on a small machine just not until `enqueue` runs
>   at the end, which is always safe.
> - **The note is announced before its next steps become task proposals.**
>   A proposal is a question to the model per next step, asked one after
>   another; the note's change event and "Notes from … are ready" go out
>   first.
> - **Voice enrolment is a shell command, not a service one.** `voice_enrol`
>   records the microphone alone, natively, and hands the sample to
>   `enrol_voice` — which means, like recording a call itself, it needs the
>   desktop shell and is simply unavailable in a browser build with no native
>   microphone access.
> - **"Owner" for the watcher's online-call check reads every signed-in mail
>   account's address and identities, not a `Profile` field** — `Profile`
>   carries no address of its own to compare an attendee list against, and
>   every mail account already does.
> - **`list_meeting_notes` returns two titles.** `title` is the call's own
>   title, from the recording; `note_title` is the note's current display
>   title, which can differ once somebody has renamed the note it became.
> - **An offer is answered by calendar and UID, not by `EventId`.** A
>   subscribed feed mints fresh event ids on every sync, so "Never for this
>   meeting" pressed after a resync would have named an event that no longer
>   exists. `MeetingOffer` and `dismiss_meeting_offer` carry the durable pair
>   instead.
> - **Every change to a recording's row goes through one lock per
>   recording.** The shell resends chunks, the pipeline saves progress and
>   `finish` moves the stage, all as read-modify-write on the same sealed
>   row; without the lock a resent chunk could vanish from the list and be
>   deleted untranscribed. A chunk that arrives after `finish` is still
>   accepted while the recording is transcribing, and refused after.
> - **Clicking the OS notification for an offer does not focus the window.**
>   `tauri-plugin-notification` 2.4 has no Rust-side click hook in this
>   version to wire one through; the click handling that exists
>   (`notify.svelte.ts`) is webview-side, for the in-app banner, not an
>   OS-level click on a notification raised from the tray. Left open, not
>   silently dropped.
>
> **macOS and Windows capture are written, not verified.** Both are
> implemented against `cpal`'s documented behaviour and its own changelog —
> the Core Audio process tap on macOS 14.6+, WASAPI loopback on Windows — but
> neither has been run against real hardware. Linux, on PipeWire, is the only
> one of the three actually tested, with synthesised speech played into a
> PipeWire sink: capture, spool, local transcription, speaker separation,
> filing, Always mode, auto-stop and crash recovery all ran for real, and
> only the summarising model was a local stand-in. The OpenAI and Gemini
> transcription tests and a summary from a real assistant model are written
> but were not run, for want of a working key.

## Offers, revisited (Oct 2026)

What "offers" means changed after the plan below was written, and where this
section and the plan disagree, this section wins:

- **Any meeting with other people is offered, not only online calls.** A
  timed, busy, not-cancelled event with an attendee besides the owner
  (`detect::is_meeting`) gets the offer; a join link is no longer required,
  and an in-room meeting is recorded from the microphone alone. The
  "Online calls only" decision below was relaxed because the person asked for
  it: they would rather be asked and say no than have a hallway-sized
  meeting go unrecorded. The poorer diarisation of one shared microphone is
  accepted.
- **Never set up means "set it up", not silence.** With no transcriber
  chosen, the offer is still made, with `ready: false`, and the interface
  turns it into a "Set up meeting notes" prompt; it is never automatic. Set
  up and then turned off is an answer, and offers nothing, as does
  `Offer::Off`.
- **The microphone is a second way in.** The desktop shell watches for
  another application taking the microphone (`jatayu-app`'s `micwatch`;
  PipeWire on Linux -- macOS and Windows are not done yet). A capture stream
  counts only while it is *running*, not merely open, and never when it is
  ours: cpal does not copy our process id onto its streams, so its
  `node.group = cpal-{pid}` mark is what identifies them. It then asks the
  service, through `meeting_now`, which meeting is on and whether it may
  offer. The answer is the calendar meeting under way if there is one, so the
  recording is tied to it, or a plain recording if not. `mic_offer` in the
  settings turns this off on its own.
- **The shell raises its own notification.** Each offer becomes an actionable
  desktop notification from `jatayu-app` (`offers.rs`, `notice.rs`), with
  buttons to take notes, to join and take notes (when the event has a link)
  and to say not now -- or, before meeting notes are set up, to set them up.
  Buttons are Linux-only for now (`org.freedesktop.Notifications` over
  zbus); elsewhere the notification is plain and the banner has the buttons.
  "Never" stays in the banner, where there is room to say what it means. The
  service no longer sends the plain
  `Notification` it used to send beside the offer, and a client with no shell
  just shows the banner. This also closes the "clicking the notification does
  not do anything" gap noted above. The tray offers the same choice as an
  item of its own, for when the notification has gone.
- **A recording the microphone noticed ends with the other application.**
  When the application that held the microphone lets go of it, auto-stop (if
  it is on) ends the recording the same way it does when a call's audio goes
  quiet, so a call joined from a browser tab does not leave notes running.
  A call only counts as the recording's own if it began with the recording
  or within five minutes of it; one that starts later (a voice message sent
  during an in-room meeting) is something else, and its end changes nothing.
- **Back-to-back meetings are still offered.** An offer that arrives while
  another meeting is being recorded is held back, not dropped, and made when
  that recording ends -- as a question, even under "Always". Locking the
  vault takes every offer down, tray and notifications included, since each
  names a meeting.

## Note quality, revisited (Nov 2026)

A real five-person call came back with twenty-five "Unknown" speakers, a
summary that kept repeating who was there, checkbox action items, no tags
and the calendar's title word for word. What changed, and where this section
and the plan disagree, this section wins:

- **The invite is the whole list of who can be speaking.** Events now keep
  `guests` (address, name, RSVP; rooms and `CUTYPE=GROUP` lists left out)
  from Google, Graph, CalDAV and subscribed feeds, and recordings copy them.
  `people::invitees` drops the owner by account address *or* profile name.
  `identify` aims for no more voices than invitees (`Params::max_voices`):
  short hint groups with no embedding fold into the nearest voice first,
  then clusters merge, most alike first, under the threshold if need be --
  but never under `cap_floor` (0.3), where two clusters are plainly two
  people (somebody not on the invite, or an invite to a list). A cluster
  merged under the threshold keeps no centroid, so naming it can never
  teach a voiceprint someone else's voice. A declined invitee is only a
  lean in the one-left-over rule, never a reason to rule them out.
- **The model names what the audio could not.** Before summarising, the
  pipeline asks the medium model who each unnamed label is, from what was
  said (people addressing each other, introductions). Only names on the
  invite are taken, only at high or medium confidence, never the owner's,
  and only for voices left `Unknown`. Answers are pinned to the labels the
  model was shown before anything is renamed. Several labels can turn out
  to be one person, or `same_as` each other (only between voices that were
  both unnamed; never folded into the owner). Names match an invitee by
  whole name or address, and by first name only when one invitee has it.
  The result is `Inferred` ("guessed" in the interface). Whatever stays
  unnamed is renumbered. If it still outnumbers the room left on the
  invite, it folds into one "Others", with no centroid. A failed request
  leaves the voices as they were.
- **The summary is told the transcript is noisy.** Misheard words, names
  and numbers, and speaker labels that can be wrong. Unclear specifics are
  marked "(unclear)" rather than guessed, unnamed voices never own an action
  ("Unassigned"), and attendees are not listed again in prose. A people
  block (who spoke, how sure the naming is, who was invited and not heard,
  with RSVPs) goes in with every request.
- **The starter template changed.** No title or `{{present}}` line (the
  details block already has them), a Key points section, and action items as
  an `Owner | Action | Due` table with one person's rows together. A vault
  whose starter is word for word the old one is upgraded when settings are
  read; an edited one is left alone. The details block names each person
  once: "Spoke", then "Also invited" with RSVPs worth saying.
- **Titles and tags.** The title is the calendar's plus a three-to-eight-word
  topic from the model ("Weekly sync: Pricing page slips to May"), or the
  date when that fails. Every note is tagged `meeting`. Once a meeting
  turns out to repeat -- a finished recording of the same series, at a
  different time -- its name becomes a tag (`weekly-sync`) on the new note
  and on the earlier ones, so the first week is found too.

## Note quality, round two (Nov 2026)

Notes were still well short of Granola's. Yogurt
(github.com/FrigadeHQ/yogurt, MIT), an open-source Granola, gets better notes
out of a small local model, and the difference was in how it cleans the
transcript and asks for the note, not in the model. Where this section and
anything above disagree, this section wins:

- **Notes are organised by topic.** The starter template is now a
  `## {{topics}}` heading -- any number of sections, one per topic, each
  headed by the model ("Pricing for the Acme renewal", "Maya's update") --
  then `## Next steps` as `**Name:** task, by when`. Fixed buckets (Summary,
  Key points, Decisions, an action table) tore decisions away from the topic
  they settled. `{{topics}}` works in any template; the old starter is
  upgraded when it was never edited. The prompt asks for short bullets that
  start with the point, the concrete details kept, small talk left out, and
  the whole meeting covered. A section the model left out is asked for once
  more on its own, and a wrapping code fence or "Here are the notes:" is
  taken off.
- **The model reads turns.** Consecutive segments from one speaker are one
  line, without timestamps (`Transcript::as_turns`); a 68-minute call was
  1,095 fragments, most of them continuing the speaker before. A call too
  long for one request has each part noted freely, and the note is written
  once from every part's notes, instead of each part filling the template
  and the filled templates being merged.
- **Echo is decided by the audio.** A mic line is dropped as the call's
  sound only when the two tracks' loudness envelopes show the speakers
  leaking into the microphone at a steady lag (`echo::EchoCheck`), and then
  by length-graded overlap, counted as a share of the mic line's own words,
  that never takes an acknowledgement. The
  old rule -- 60% of the shorter line's words within 1.5 s -- dropped the
  owner's own short replies even on headphones.
- **A sentence is not cut at a chunk boundary.** When speech runs across
  the 30-second boundary, the turn is sent whole with the start of the next
  chunk, and `ChunkMeta::head_ms` records what of that chunk was already
  sent; a turn that would pass 28 s is cut at its quietest 100 ms. Needs
  the speech kit's voice detection; a live call's chunk waits for its
  successor before early transcription.
- **Names and words are spelled right.** `vocab` builds the recogniser's
  prompt in sentences from the calendar title, the invitees, companies read
  from work addresses and a new Settings list (`MeetingSettings.vocabulary`),
  gives the summary a spelling rule, and respells a capitalised word one edit
  off one of them -- never a word the transcript also writes in lower case,
  never a plural, never a sentence's first word. Only the owner's addresses
  on this meeting's invite name a company.
- **Made-up lines are dropped.** `hallucination::clean_line` takes out the
  prompt read back, prompt names used as a speaker label, stock subtitle
  lines over faint audio, noise tags, Whisper's own no-speech verdict, and
  loops cut back to one saying.
- **A meeting in a room is said to be one.** A meeting somebody else was
  invited to, with at most 2% of the words from the computer's sound, was
  most likely held in a room and heard on the microphone (a demo the owner
  talks through is still a call). With the speech kit and the owner's
  voiceprint, and nothing at all on the system track, the mic's voices are
  told apart like a call's; a voice close to the owner's is folded back into
  the owner rather than risk handing their words to someone else. Otherwise
  every line keeps the owner's label, `Transcript::room` is set, and the
  summary is told that if the lines read like several people, it should
  credit the owner only when a line makes it clear.

## Models in memory (Nov 2026)

The speech kit and the recognisers used to be loaded once and kept until the
app quit -- along with a load that had failed, so downloading a model after a
failed first try needed a restart. Every model that runs on this computer
now goes through `jatayu_service::local::resident`: loaded on first use,
shared while in use, and let go of once nobody has used it for 15 minutes
(`IDLE_AFTER`) -- never while a pipeline still holds it, however long ago it
was handed out. Loading one again takes a few seconds, the cost of not
keeping a recogniser, the speech kit and a decision model in memory together
all day because each was used once. A failed load is not kept. The model
files moved from `meeting::models` to `local::files`, which now lists the
decision models as well; see docs/plans/mail-sorting.md's "On this computer".

## Speech is the platform's (Nov 2026)

The transcriber is no longer chosen here. How speech becomes text -- the
backend, its model, the recogniser's language and the key -- is the speech
model, the fifth card in Settings → Models (`ModelSettings.speech`, see
docs/plans/models.md's "The speech card"), so the next thing that listens
uses the same choice instead of growing a copy of it. Meeting notes read it:
`Vault::speech_and_keyed` for whether the switch may go on, and
`Vault::speech_access` for the transcriber the pipeline builds. What stays
here is what is about meetings -- the switch, offers, calendars, templates,
the vocabulary (still told to the recogniser), voiceprints, auto-stop, the
summary budget. The Meetings tab shows the speech model in a line, with a
button that opens Models.

- Turning meeting notes on is refused, with a reason that points at
  Settings → Models, when no usable speech model is chosen. Changing the
  speech model while they are on is a save of the models, which never
  refuses for meetings' sake; the Meetings tab says what is wrong, and a
  recording will not begin until it is fixed.
- The speech kit and the recognisers are downloaded on the speech card. The
  commands are the same `speech_*` ones, still under the `Meetings` scope.
- `use_assistant_key` is gone: OpenAI speech files its key under OpenAI's
  endpoint, which an OpenAI language model's key is already under. (Vaults
  from before this were moved once at unlock; 1.0 dropped that carry-over,
  every remaining vault having been moved.)

## Qwen3-ASR (Nov 2026)

Parakeet trails Whisper on Indian-accented English, and Whisper large-v3
loops on it. In a 2026 comparison on Common Voice's Indian accent
(arXiv 2604.21276), Qwen3-ASR 1.7B had 7.8% WER, canary-qwen-2.5b 7.2%,
Qwen3-ASR 0.6B 11.1%, whisper-medium 13.2% and whisper-large-v3 19.0%. So
both Qwen3-ASR sizes are local recognisers now, beside Parakeet and Whisper.

- They are audio language models: an encoder llama.cpp calls a multimodal
  projector (`mtmd`) feeding a Qwen3 that writes what it heard. They run
  through `local::llama`, not sherpa-onnx, so only a build with both
  `speech` and `decisions` has them -- the desktop app, not the server,
  whose speech card does not offer them.
- llama.cpp's `mtmd` is built standalone, without `common`, so the regex
  clash with sherpa-onnx (`local::llama`'s doc) does not come back.
- Graphics cards as for a decision model: on the card when both files and a
  window's working memory fit, the processor otherwise, and a processor copy
  for a clip that finds no room after all.
- A turn longer than 30 s is cut at its quietest 100 ms in the last 5 s
  before the limit, as Qwen's toolkit cuts long audio. Settings' language,
  when it is one of Qwen's thirty, is put in the prompt
  (`language English<asr_text>`); otherwise Qwen detects it.
- No timestamps. Nothing here needed Parakeet's: a turn's start and end come
  from the voice detector.
- "Check speed" writes three tokens a second, measured on real speech.
  Writing past where the model would stop makes it repeat itself until it
  is cut off, which was timing a whole budget of repeats.

Measured on the Phonon voice, all words right for every model. On an
8 GB desktop GPU, the 1.7B ran 20-36x real time. On a desktop processor alone,
the 1.7B ran 1.3-2.7x, the 0.6B 4.4-6.3x and Parakeet 15-21x. On that 8 GB
card the 1.7B does not fit beside a decision model the app already holds
there (about 2 GB), and then it goes to the processor. Not yet measured on
Indian-accented speech here.

## One meeting, one note (Nov 2026)

The person's notes over three weeks showed five faults, and a look at the
records explained each.

- **Calls joined without pressing "Take notes" had no meeting.** A call
  noticed from the microphone was recorded as "Call on Google Chrome input"
  or "Call on Slack", and nothing ever looked at the calendar again. With no
  invitees there was no cap on voices, no naming, no series and no area.
  Now, once the words are known and before voices are told apart, the
  pipeline asks which meeting it was (`meeting::linking`,
  `pipeline::link`). Candidates are the person's own meetings (calendar
  filter, skipped series, and never one they declined) whose time overlaps
  the call's. The times settle the plain case -- one meeting that the call
  and the meeting mostly share -- and the model decides the rest from the
  candidates, their invitees, the program that had the microphone and what
  was said. Only a high or medium answer files it, and a meeting that
  already has a recording of its own takes only a sure one (obvious, or
  high): a separate short call just after a recorded meeting is usually a
  different conversation. A title the person typed is kept; only the
  shell's own ("Call on ...", "Call", "Recording") is replaced.
- **A rejoin made a second, unfiled note.** After the first recording of a
  meeting existed, `meeting_now` stopped naming that meeting, so coming back
  to the call became a plain "Call on ..." recording. A meeting whose last
  recording ended within `REJOIN_WINDOW_MS` (ten minutes) is named again,
  with a `resume` hint, and a recording begun for it `continues` the earlier
  one (`Recording.continues`, set by `spool::begin` for the same meeting, or
  when the shell says so, or by the linker when it is sure). It takes the
  earlier part's meeting, title and template, and its words go into the
  earlier part's note: the pipeline writes this part's transcript after the
  earlier one (`Transcript::replace_part`, idempotent under retries) and
  summarises both, waiting for the earlier part to finish first. The shell
  carries on without asking only when the call app let go of the
  microphone, the same app takes it back within the window, the meeting (if
  any) is the same one and a recording could start; after a stop the person
  pressed, or from another app, it asks, in the same note's name, and any
  other call gets the ordinary offer.
- **Back-to-back meetings ran together.** The shell's microphone watcher
  saw one session for as long as anything held the microphone, so moving
  from one call straight to the next produced no event at all, and the next
  meeting's offer waited for a recording that never ended. The watcher now
  reports a *handover* -- the call's capture stream replaced by a different
  one (leaving one Meet and joining the next, a Slack huddle then a Meet);
  a short gap in the same stream (a mute, a device switch) is not one. On a
  handover the shell asks which meeting is on; a different one that started
  after the current recording, once the current meeting is over or about to
  be (or, for a call with no meeting, once the next one has started or is
  two minutes off), ends this recording. The next meeting's recording then
  begins by itself only when the settings would have begun it anyway
  ("Always", or the countdown); otherwise it is offered. That is the split
  Screenpipe makes, and for the same reason: the calendar alone cannot tell
  a meeting running over from the next one starting. On macOS the stream
  identity is the process, so two meetings in one browser are not split.
- **Nothing showed until the summary was written.** The note now exists the
  moment the call ends: the meeting's title and details, a line saying the
  summary is being written, and the transcript so far (owner and "Others"
  until voices are told apart, then the voices). The same note is filled in
  when the summary is ready, and a person who typed into it meanwhile keeps
  their text below the summary. A failed summary leaves the draft, with the
  reason, and Retry; discarding the recording takes an untouched draft away
  with it. The open note reloads itself when the pipeline writes.
- **Dozens of "Unknown" voices.** Fragments of a second or two embed
  unreliably through a call's codec, and with no invitees nothing bounded
  the clusters, so a two-person call came back with sixty voices, nearly all
  under thirty words. Now a voice must have spoken for long enough to be a
  person (ten seconds, and either three per cent of the remote speech or
  three quarters of a minute), and a shorter one joins the voice it sounds
  most like -- the small-cluster absorption pyannote and Anarlog use, done
  before the cap, never after it, or the cap merges real voices to reach its
  count. A call with no invitees is capped at five remote voices; the model
  is asked which unnamed labels are one voice even without an invite; and
  folding leftover voices into "Others" spares a main speaker (a real call
  came back with "Others" holding 68% of the words). On two 20-minute
  podcast clips sent through a 16 kbit/s Opus call codec, the old code found
  14 and 29 voices, the new one 2 and 3. Steps in the notes belong to people
  heard, named on the call or invited, or to the owner ("You", "Me", their
  addresses); any other owner the model writes, and every voice label,
  becomes "Unassigned" (`prompt::settle_owners`), and a step asked of
  someone by name and accepted is theirs whoever's voice said yes.

A microphone that fails mid-call and cannot be reopened no longer throws the
recording away: the shell keeps the system audio, tries the microphone again
for a minute, and then finishes what it has. And the speech kit installed
before sherpa-onnx re-published its speaker-embedding model one byte larger
counts as installed again; without that, every build since the catalogue
took the new size refused meeting notes on a machine set up before it.

The app already knows when a call is about to start, who was invited, and
how to write a note, and it already has a model it trusts to write one. What
it cannot do is hear. This plan gives it ears for the length of a call: it
offers to take notes when a call starts, records both sides, turns the
recording into a transcript that says who said what, writes a note in the
shape the person asked for, keeps the transcript, and then throws the audio
away.

## What this is

- **An offer, not a habit.** When a calendar event that looks like an online
  call starts, the app asks *"Take notes for Design sync?"*. Nothing is
  recorded until somebody says yes. A call that is not on the calendar can
  be recorded from the notes app with the same pipeline.
- **Two tracks.** The microphone is you. What the computer plays is
  everybody else. Keeping them apart from the first sample is the cheapest
  speaker identification there is, and for a one-to-one call it is the only
  identification needed.
- **Transcription on this machine, or somewhere the person chose.** A
  built-in local model, OpenAI, Google, or any server that speaks OpenAI's
  transcription API (whisper.cpp's server, Speaches) through a base URL, in
  the same way the assistant already reaches Ollama.
- **Names, not "Speaker 2".** Voices are matched against the event's
  attendees using voiceprints held in the vault. A voice nobody has named
  yet is asked about once in the note, and after that it is recognised.
- **The summary is written by the assistant's model**, the one in
  `AgentSettings.assistant_model`, following a template the person edits in
  Settings.
- **The note keeps the transcript and never the audio.** The spool is
  deleted the moment the note is written.

## Decisions already made

- **Online calls only.** *(Relaxed: see "Offers, revisited" above.)* In-room
  meetings on one microphone are a different problem: no channel split and
  far worse diarisation. They were out, and the design does not bend to
  accommodate them -- they are recorded as one track and nothing more.
- **No consent tooling.** No announcement, no chat message, no
  per-jurisdiction logic. The person running the app answers for that.
- **The audio is not kept.** The transcript text is kept, with timings and
  speakers. The raw audio lives in a sealed spool only until the note
  exists, or until a failed run is retried or discarded.
- **Capture uses one cross-platform library: `cpal` 0.18.** As of 0.18 it
  captures system output on all three desktops. On Windows that is WASAPI
  loopback. On macOS 14.6+ it is a Core Audio process tap. On Linux, the
  native PipeWire host exposes the default sink as a device whose input
  stream is the sink's monitor. The same call opens both tracks everywhere:
  `build_input_stream` on the default input device, and on the default
  output device. No Swift sidecar, no per-OS module of our own.
- **Summaries use the assistant's model, not the quick model.** It is the
  model the person chose to reason with, and a summary of an hour's call is
  reasoning. The quick model's twelve-second, no-retry policy is also the
  wrong one for this job.
- **Identity is always worked out locally**, whichever backend transcribes.
  A voiceprint is biometric data. It does not leave the machine, and no
  provider is asked to recognise anybody. This also makes attribution
  consistent across chunks, which remote diarisation is not (see *Risks*).
- **Recording is native, in the Tauri shell.** The webview gets no
  microphone permission; `capabilities/default.json` does not change. The
  capture code sends PCM to the service through a command, so in-process
  and remote-client mode are the same code.
- **The pipeline runs where the vault is open for writing**, as a
  supervisor task, for the same reason mail sync does.

## The libraries

| Need | Crate | Licence | Why this one |
|---|---|---|---|
| Capture, both tracks, three OSes | `cpal` 0.18 | Apache-2.0 | Loopback on all three desktops as of 0.18; already the Rust default for audio I/O |
| Resampling to 16 kHz mono | `rubato` | MIT | Pure Rust, and every speech model wants 16 kHz |
| Chunk files | `hound` | Apache-2.0 | WAV in and out, nothing else. We send WAV rather than encode Opus: a ten-minute 16 kHz mono chunk is 19 MB, under OpenAI's 25 MB request limit, and it avoids an encoder dependency |
| VAD, local ASR, diarisation, speaker embeddings | `sherpa-onnx` 1.13 | Apache-2.0 | One dependency for four jobs: Silero VAD, Whisper and Parakeet recognisers, pyannote segmentation with clustering, and an embedding extractor with a speaker manager. Links statically; ONNX, no Python |
| OpenAI and OpenAI-compatible transcription | `reqwest` 0.13 (add `multipart`) | — | Already in the tree. `rig-core`'s `TranscriptionModel` returns text only and has nowhere for `diarized_json` segments or `chunking_strategy` to go, so a client of about two hundred lines is simpler than working round it |
| Gemini transcription | `reqwest`, `generateContent` with a response schema | — | Same argument; rig's Gemini transcriber is a fixed "transcribe this" preamble |

Rejected:
- **`audio-recorder-rs`:** a 0.1 crate with one author, doing what cpal now does.
- **`whisper-rs`:** only a recogniser. We would still need VAD and diarisation from elsewhere.
- **pyannote and WhisperX:** the best diarisation available, but they need a Python sidecar.
- **Meetily and Hyprnote:** worth reading, since they are Tauri and Rust notetakers, but their capture code predates cpal's loopback support and is not something to vendor.

`THIRD-PARTY-NOTICES.md` gains cpal, rubato, hound and sherpa-onnx, plus the
model licences below.

### Models

Models are never bundled with the app. They are downloaded on first use into
the app's data directory, not the vault: they are neither secret nor
per-vault. Each download is pinned by URL and SHA-256 in code.

- **Speech kit** (about 40 MB, needed from phase 2 on): Silero VAD,
  pyannote `segmentation-3.0`, and a 3D-Speaker embedding model.
- **Local recogniser** (phase 4, the person picks one):
  - *Parakeet TDT 0.6B v3*, int8: English and the major European languages, several times faster than real time on a laptop CPU.
  - *Whisper large-v3-turbo*: any language, slower.
  - *Qwen3-ASR 1.7B* and *0.6B*, 8-bit, through llama.cpp: thirty languages,
    and the best open model at accented English. See "Qwen3-ASR (Nov 2026)".

## The shape of it

```
 ┌─ jatayu-app (desktop only) ───────────────────────────────┐
 │ capture.rs   two cpal streams → 16 kHz mono i16 → 30 s       │
 │              frames, level meters, device-change handling    │
 │ commands     meeting_start / meeting_stop / meeting_levels   │
 └───────────────┬─────────────────────────────────────────────┘
                 │ meeting.append(recording, track, seq, pcm)   (in-process or remote)
 ┌─ jatayu-service ▼──────────────────────────────────────────┐
 │ meeting/watch.rs      the offer: events starting now          │
 │ meeting/spool.rs      sealed chunk files, crash recovery      │
 │ meeting/pipeline.rs   supervisor task, one per recording:     │
 │     vad → transcribe → identify → merge → summarise → note    │
 │ meeting/transcribe/   {local, openai, gemini}.rs  one trait   │
 │ meeting/speech.rs     sherpa-onnx: vad, diarise, embed        │
 │ local/files.rs        download + checksum (all local models)  │
 └───────────────┬──────────────────────────────────────────────┘
 ┌─ jatayu-core ▼─────────────────────────────────────────────┐
 │ meeting.rs   records; is_online_call(); the template filler;  │
 │              prompt builder; chunk plan for map-reduce;       │
 │              merge of two tracks, echo removal; speaker       │
 │              matching given embeddings — all pure, all tested │
 │ store/meetings.rs   the store trait + conformance tests       │
 └──────────────────────────────────────────────────────────────┘
```

This is the house split again: core decides and cannot open a socket or a
device; the service owns the sockets and the models; the shell owns the
hardware.

### The transcription trait

```rust
/// One backend. Handed one track's speech, in chunks it may assume are
/// under its own size limit; returns what it heard, with times relative
/// to the chunk.
#[async_trait]
pub trait Transcriber: Send + Sync {
    fn limits(&self) -> Limits; // max bytes and seconds per request
    async fn transcribe(&self, chunk: &SpeechChunk, hints: &Hints) -> Result<Vec<RawSegment>>;
}

pub struct RawSegment {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
    /// The backend's own label ("A", "speaker_1"), if it diarises. Only
    /// ever a hint: identity is settled locally.
    pub speaker_hint: Option<String>,
}
```

`Hints` carries the language and a prompt built from the event title and
attendee names. Every one of these recognisers spells names better when
told them.

| Backend | Request | Segments | Speaker hint |
|---|---|---|---|
| Local (sherpa) | none: VAD turn → recogniser | exact | from local diarisation |
| OpenAI `gpt-4o-transcribe-diarize` | multipart, `response_format=diarized_json`, `chunking_strategy=auto` | yes | yes, per request |
| OpenAI `gpt-4o-transcribe` | multipart, `json` | one per VAD turn, since we send turns | no |
| Compatible (`whisper-1`-style) | multipart, `verbose_json`, segment timestamps | yes | no |
| Gemini | `generateContent`, inline audio (Files API above 20 MB), response schema `[{start, end, speaker, text}]` | approximate | yes |

Whatever the backend, speech is cut locally with VAD first, and silence
never crosses the wire. On a call your microphone is silent most of the time
anyway, so this roughly halves what is sent.

### Who said what

The identity stage runs after transcription and in the same way for every
backend:

1. **Mic track → the vault owner.** No inference.
2. **System track → turns.** If the backend gave speaker hints, its segments
   are the turns. If not, local diarisation of the system track provides
   them, and each transcript segment takes the speaker it overlaps most.
3. **Every turn → an embedding** (sherpa, locally). Turns are clustered
   across the *whole* meeting, not per chunk, so "speaker A" in chunk one
   and "speaker B" in chunk two can be the same person.
4. **Every cluster → a person**, by cosine similarity against stored
   voiceprints. Candidates are limited to the event's attendees plus
   anybody explicitly added. The threshold is conservative: a wrong name is
   worse than "Unknown 1".
5. **The special case:** if exactly one attendee besides you is unmatched
   and exactly one cluster is unknown, that cluster is that attendee,
   marked *inferred*.
6. **Whatever is left** is labelled "Unknown 1", "Unknown 2", and the note
   shows a chip on each: *"Who is this?"*, offering the attendees. Choosing
   one relabels the transcript, updates or creates that person's
   voiceprint, and offers to rewrite the summary.

The model is never asked to guess names. It may *propose* one ("Unknown 1
was addressed as Petra three times") as a chip, and a proposal is never
applied without a press.

### Echo

Without headphones, the microphone hears the speakers and your track
contains everybody. `core::meeting::merge` drops a mic segment when a
system segment overlaps it in time and the text is near-identical
(normalised token overlap above a threshold). This is a pure function with
a table of real transcripts as tests. The recording pill also says *"Using
speakers? Headphones give cleaner notes"* the first time it detects echo.

### Summarising

Placeholders are filled before the model sees anything:
- `{{title}}`, `{{date}}`, `{{start}}`, `{{end}}`, `{{duration}}`
- `{{organizer}}`, `{{attendees}}`, `{{present}}` (who actually spoke), `{{calendar}}`

After that, **a heading is kept verbatim and the text under it is an
instruction**, which the model replaces with content.

```markdown
# {{title}}
{{date}}, {{start}}–{{end}} · {{present}}

## Summary
Three sentences: what the call was for and where it landed.

## Decisions
Bullets. Only what was actually agreed, with who agreed it.

## Action items
- [ ] Owner — what — by when, only if a date was said.
```

## What the open questions were settled as

- **Models:** no defaults, locally or remotely. The person picks and
  configures the transcriber -- since Nov 2026 the speech model, in Settings
  → Models -- and the switch is disabled until they have.
  The OpenAI model field offers `gpt-4o-transcribe-diarize` and
  `gpt-4o-transcribe` as suggestions, not as a preselection.
- **"Always" mode:** offered. Detected calls on the chosen calendars are
  recorded without asking, and the pill is always visible.
- **Links between notes and events:** not in this change. Meeting details
  are written into the note body, and the recording history row is the
  only thing that knows which event a note came from.
- **Purpose:** a meeting note is filed under its calendar's role
  automatically.
- **Transcript in search:** indexed as part of its note.

## Another meeting, and a stop by mistake (Nov 30 2026)

The owner: leaving a meeting and joining the next at once sometimes carried the
new call on into the first meeting's note; there was no way to end the
recording and start another; and a recording stopped by mistake could not be
resumed.

* **Why the wrong rejoin.** A call that starts within the rejoin window, in
  the same application, after the last call ended by itself, is carried on
  without asking -- and the calendar still says the first meeting is on when
  somebody leaves it a few minutes early, or the next meeting is not on a
  calendar at all. Now a stop within `ROLLOVER_LEAD` (5 min) of its meeting's
  end, or after it, is never carried on by itself (`LastStop::near_end`): the
  call is asked about, and the ask offers **New note** beside **Continue**,
  on the panel and in the window's banner (`OfferAnswer::Fresh`).
* **Kept apart.** `Recording::apart_from` names the recording a note is
  deliberately not part of. `begin_recording { apartFrom }` carries nothing
  on (neither `continues` nor the service's own `continued_by`) and drops that
  recording's meeting if it was given; the pipeline's late calendar link never
  files it under that meeting and never derives `continues` for it.
* **Separate note.** A recording that carries on an earlier one says so on its
  card ("Added to the notes taken earlier in this meeting") and has *Separate
  note*: `separate_recording` clears `continues` while it is still being made,
  sets `apart_from`, drops the inherited meeting and gives it its own title;
  nothing has been written into the earlier note yet, since a later part
  adopts the note only once its call ends.
* **New note.** Every other recording card has *New note*, and the tray has
  "Start a new note": the recording is stopped (as a rollover, so nothing is
  offered to carry it on) and a new one begun at once, apart from it, for the
  calendar meeting on now if there is one other than its own -- asked before
  the stop, while the running recording keeps its own meeting out of the
  answer -- else as a call of its own.
* **Resume.** A recording stopped by hand leaves a "Notes stopped" card for two
  minutes, once its capture has finished, whose *Resume* begins a recording
  that carries it on (`Carry::On`), exactly as a rejoin does.

## Calls back to back (Dec 2026)

A Slack huddle or WhatsApp call followed at once by a Google Meet or Zoom
meeting was merged into one note, and now and then one call was split in two.
Two causes: `meeting_now` offered the calendar meeting starting within five
minutes whatever application held the microphone (a huddle begun at 10:56 was
tied to the 11:00 Zoom meeting, so the Zoom call looked like the same meeting
when it took the microphone over), and a stream that changed hands with no
calendar change split nothing, while a call that ended and the same
application took the microphone again within ten minutes was carried on
blindly.

**Split eagerly, put back together when it was the same call.**

* **The shell splits.** At a handover it cannot judge it stops recording A and
  begins B with `Recording::follows = Some(A)`, and stores the call application
  in `Recording::app`. `spool::begin` keeps the event B was begun with (even
  A's), takes nothing from A, and does not derive `continues`; a person's own
  `continues` or `apart_from` still wins and `follows` is then only history.
  *Separate note* works on a follows recording (sets `apart_from`).
* **`meeting_now` takes the application** (`MeetingNowArgs.app`) and skips an
  event whose join link `calls::app_fits_link` says cannot be that
  application (`Fit::No`). A browser, no application, or a link on a service
  not known all still fit. The late calendar link (`pipeline/link.rs`) drops
  such candidates too, using `Recording::app`, else the program in a
  "Call on <app>" title.
* **`pipeline/follow.rs::settle_follow`** runs in `run_recording` just before
  `link_to_calendar`, once B's words are in, and only while B follows a
  recording that is still there and neither `continues` nor `apart_from` is
  set. It judges, cheapest first: `calls::obvious` (different known apps,
  different meetings, goodbyes then hellos); the decision model if set up and
  ready (trusted at probability 0.6 or more); the language model, one word;
  `calls::fallback`. A model error is logged at warn and falls through. A's
  last ~90 s come from its `partial` or, once it is done, its note's
  transcript; B's first ~90 s from its `partial`.
* **Same call:** `continues = A`; B takes A's meeting when it has none, A's
  title when its own was made up, A's template; B's own draft is folded into
  A's note at once (`ensure_draft`) and the combine gate parks B until A is
  finished.
* **New call:** `apart_from = A`. When both were filed under one meeting X the
  application decides who keeps it (the one whose app cannot be X's service
  loses it), else the time (B keeps it when it began at or after X's start
  less five minutes and A began before; otherwise A). B losing it: event
  cleared, `link_checked` reset, a title that was X's becomes "Recording", so
  linking looks again. A losing it, if A is not yet `Done`: event cleared and
  `link_checked` set; a `Done` A stays filed under X as well.
* Writes happen under `spool::mutate_recording`, re-checked, so a *Separate
  note* pressed meanwhile wins. Logs carry ids, the verdict and which judge
  decided, never titles or words.

Not verified: no run against a real decision model or a real call (tests use
scripted summarisers); the rules in `calls` were written by another hand and
the tests here lean on them (goodbye/hello, differing apps, `SAME`/`NEW`);
the draft note of a B that loses its meeting is retitled only through the
usual draft refresh, which leaves a note the person has edited alone.
