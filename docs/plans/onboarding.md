# Onboarding: the setup wizard and the soul interview

Agreed with the owner on 2026-11-29. Somebody new -- setting Jatayu up for the
first time, or invited onto somebody else's server -- is taken through a
wizard that leaves the application properly configured, with sensible
defaults at every step. The assistant's soul, which few people know how to
write, is drafted for them from a short interview.

## Principles

- **Easy start, nothing locked in.** A preset fills everything at once; every
  choice can be changed in the wizard or later in Settings.
- **Ask only what blocks something now.** Every step can be skipped; what was
  skipped becomes a "Finish setting up" card on Home.
- **The wizard reuses the Settings panels' logic**, never a second copy of a
  form. Where a panel is too big for a wizard step, the step is a compact view
  over the same store and the same commands, with "More in Settings".
- **Model names come from the provider's own list**, with a preference rule to
  pick the default. Hard-coded only where no list exists (our own catalogue
  of models that run on this computer).

## Flow

1. **Start** -- *Set up a new Jatayu* or *Connect to an existing one*. The
   connect side lists servers found on this network and on the person's
   tailnet.
2. **Vault** -- password; storage options folded away (unchanged).
3. **AI** -- a provider preset, then a per-slot review.
4. **Getting to know you** -- the interview.
5. **Accounts** -- mail and calendar; sync starts in the background.
6. **Apps** -- which apps are on, then quick per-app steps (feed sources
   pre-picked from interests; mail categories).
7. **Devices & people** -- a pairing QR for the person's own devices; invites
   when they chose *me and others*.
8. **Done** -- summary; skipped items become the Home card.

Resumable (a sealed `SetupProgress` record), re-runnable from Settings →
General, "Skip setup" on every screen. Somebody invited onto a server skips AI
by default ("Use the server's models"), with an override.

## Start, devices, discovery

- *New Jatayu* asks two independent things: **who will use it** (just me / me
  and others) and **"Use it from your phone and other computers"** (on by
  default: Share on the network, each device paired once with a one-time
  code over TLS pinned to this computer's certificate).
- *Connect* lists discovered servers as cards; picking one fills the address.
  A code or password is still needed. Discovery never connects by itself.
- A server announces itself (DNS-SD `_jatayu._tcp` on the local network) while
  it accepts other devices or people: a personal server under the machine's
  name, a household server under the server's name, never who uses it. A
  client also asks the local tailscaled for the tailnet's peers and probes
  each on Jatayu's port.
- Trust: a LAN announcement is anybody's claim, so a server found there only
  says where to look -- connecting still needs the pairing link copied from
  that computer. A tailnet peer's address is vouched for by Tailscale's keys,
  so one found there may be paired with by code (or joined by password) with
  the fingerprint the probe saw; seen on both, the tailnet entry is kept.
- Phones: the wizard is full-bleed with a "Step N of 6" header, a sticky action
  bar above the gesture area, 44 px touch targets and Android's back button
  stepping back through the wizard.

## AI providers

Presets: **OpenAI · Google · Anthropic · OpenRouter · Local · Custom**. One key
fills every slot that provider serves; a per-slot review lets any slot point
elsewhere (OpenRouter for the language models, Google for the voice, ...).

| Slot | Providers |
|---|---|
| Large / Medium / Small | OpenAI, Google (OpenAI-compatible endpoint), Anthropic (OpenAI-compatible endpoint), OpenRouter, Local, any OpenAI-compatible address |
| Decision | **The provider's own decision API by default**: Gemini Decisions (Google), OpenAI Decisions, Jev (OpenRouter / TypeSafe), local d3. **Any language model may replace it** (`DecisionApi::Llm`); Anthropic's preset uses Haiku |
| Speech to text | OpenAI, Google, OpenRouter (OpenAI-compatible), Local, any compatible address |
| Voice | OpenAI (unchanged), **Gemini TTS (new)**, OpenRouter (OpenAI-compatible), Local, any compatible address |
| Images | OpenAI, **Google (new)**, **OpenRouter / any compatible address (new)**, Local |

- A preset with gaps (Anthropic has no speech, voice or pictures) asks how to
  fill them: this computer, or another key.
- Every cloud slot takes an OpenAI-compatible base URL.
- Local runs a hardware check to size models; downloads run in the background.
- Anthropic goes through its OpenAI-compatible endpoint.
- OpenAI's own speech models retire on 2027-01-06; their fallback is left for
  later, deliberately.

## Getting to know you

The assistant interviews them: chips first, free text optional, every
question skippable, answers by voice where speech is set up. What comes out
goes where it belongs, not all into the soul:

| Topic | Where it goes |
|---|---|
| How it should treat you | Soul (`AgentSettings.instructions`) |
| Interests (politics, sports + teams, film, music, ...) | Feed sources, brief topics, About you |
| Schedule (wake/sleep, work, busy days) | Working and quiet hours, brief times, days it leaves you be |
| Family | Keeping in touch (circles, occasions) |
| Priorities | Areas and goals, About you priorities |
| Hobbies | About you, suggested habits |

A **"Here's what I'll set up"** review comes before anything is written.
Without a working model it is the same questions as a plain form, and the
soul is composed from the chips. Settings → Assistant → **"Help me write
this"** runs it again with the current answers filled in.

## Assistant name

Always "Jatayu" (the wake word is trained on it). A stored custom name is
ignored but kept, so customising can come back without a migration.

## Deferred

- A fallback for OpenAI's voice when its speech models retire (2027-01-06).
- Custom assistant names.

## How it is built (contract, Nov 29 2026)

Laid first and compiled; the agents code against it.

- **Core** (`jatayu-core`): `setup.rs` (`SetupProgress`, `Audience`,
  `InterviewAnswers`, `FamilyMember`, `InterviewDraft`, `DraftGoal`,
  `DraftHabit`, AAD `jatayu.setup-progress.v1`), schema v38 `setup_progress`
  singleton, `Vault::setup_progress` / `save_setup_progress` (`None` = a vault
  made before the wizard, never walked through it). `DecisionApi::{Google,
  Llm}` with `DecisionConfig::request_url`; `SynthesiserConfig::Google`;
  `ImageGeneratorConfig::{Google, Compatible}`. Every Google slot's endpoint is
  `speech::GOOGLE_ENDPOINT`, so one Google key serves decisions, speech, voice
  and pictures; the Google *language* models use the OpenAI-compatible
  endpoint `…/v1beta/openai` (a key of its own, set by the wizard too).
- **Service commands** (`domains/setup.rs`, scope Agent): `setup_progress`,
  `save_setup_progress`, `draft_interview` (→ `interview::draft`),
  `list_models {kind, endpoint, key?}` (→ `modellist::list_models`),
  `machine_info` (→ `modellist::machine_info`).
- **Shell command** (desktop only): `find_servers` → `jatayu_server::discovery::find`.
- **UI**: `app.setup` / `app.pendingSetup` / `beginSetup` / `loadSetup` /
  `setupPending` and screen `'onboarding'` in `state.svelte.ts`; `canShow`
  honours `setup.appsOff`; store `lib/onboarding.svelte.ts` (STEPS, StepProps,
  `onboarding.*`); steps under `components/onboarding/`; `SetupChecklist.svelte`
  above Needs attention on Home; `lib/providers.ts`; mocks in `lib/mock-setup.ts`
  (`?fresh` makes the mock vault a new one).

| Agent | Owns |
|---|---|
| RA | `service/decision.rs` (Google + Llm), `service/images/*` (Google, Compatible) |
| RB | `service/speech/synth/{mod.rs,gemini.rs}`, `service/modellist.rs`, `service/llm.rs` (Anthropic dialect), one key-by-endpoint fn in `core/vault/llm.rs` |
| RC | `server/discovery.rs`, `server/web/tailscale.rs` (peers), `server/client.rs` (probe), `server/Cargo.toml`, `app/sharing.rs`, `cli/serve.rs`, `cli/serve_multi.rs` |
| RD | `service/interview.rs`; the assistant's name forced to Jatayu across core, service and chat |
| UA1 | `onboarding/Onboarding.svelte`, `onboarding/DoneStep.svelte`, `SetupChecklist.svelte`, `Setup.svelte`, General in `SettingsView.svelte` (re-run + apps) |
| UA2 | `onboarding/{AccountsStep,AppsStep,DevicesStep}.svelte` (+ helpers under `onboarding/`), `Connect.svelte` (found servers) |
| UB | `onboarding/AiStep.svelte` (+ helpers), `lib/providers.ts`, `ModelsPanel.svelte`, `AdminModels.svelte`, `lib/accounts.ts`, `lib/models.svelte.ts`, model mocks in `lib/mock.ts` |
| UC | `onboarding/YouStep.svelte`, `components/interview/*`, `lib/interview.ts`, `AgentPanel.svelte`, `lib/agent.svelte.ts` |

The desktop cannot host a multi-user server itself (that is `jatayu serve
--multi-user`, not shipped with the app), so *me and others* ends with a
guided step: the exact `jatayu admin init --adopt …` / `serve --multi-user` /
`users add` commands for this vault, and AdminInvite when this window already
holds the server's admin token.
