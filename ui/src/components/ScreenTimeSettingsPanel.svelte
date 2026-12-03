<script lang="ts">
  // Settings → Screen time, in two halves that live in different places.
  //
  // "This computer" is the machine this window runs on: whether it records,
  // what it is called in reports, how it sees the window in front, the GNOME
  // extension where that is how, and the browsers sending it websites. Each
  // machine answers for itself, so two computers on one vault each show
  // their own here.
  //
  // On the phone app that half is "This phone" instead, answered by the
  // phone shell (`phoneSync`, docs/plans/phone.md): whether the phone sends
  // its app usage and under what name, the focus guard that keeps Screen
  // time's limits on it, what either still needs the system to allow --
  // each a button to the system's own dialog or page -- and when it last
  // synced. A phone has no desktop collector, so nothing of "This computer"
  // applies to it.
  //
  // "For this vault" is the same on every machine: when to stop counting for
  // want of input, whether window titles are kept, how long the detail is
  // kept, and deleting what was recorded.
  //
  // A browser's connection code is shown once, in this component's own
  // state, and gone when the tab closes: it carries a token that can add
  // screen time to this vault, and there is no asking for it again -- only
  // connecting the browser afresh.

  import { onDestroy } from 'svelte'
  import { phoneSync } from '../lib/phonesync.svelte'
  import { screentime } from '../lib/screentime.svelte'
  import { plural, relativeTime } from '../lib/format'
  import { startOfDay, todayIso } from '../lib/time'
  import type {
    BrowserConnection,
    PhoneFeatureName,
    PhonePermission,
    ScreenTimeSettings,
  } from '../lib/types'
  import Icon from './Icon.svelte'
  import Loading from './Loading.svelte'
  import SiteLimitsEditor from './SiteLimitsEditor.svelte'

  // Where this device stands, asked whenever the page opens: a permission
  // may have been taken away in the system's settings since, and nothing
  // tells the app.
  if (phoneSync.here) void phoneSync.load()
  else void screentime.refreshStatus()
  // The vault's half comes with the app's first load; opened straight from
  // Settings, before the app ever was, it is loaded here.
  if (!screentime.loaded) void screentime.start()

  const status = $derived(screentime.status)
  const settings = $derived(screentime.settings)

  const BACKENDS: Record<string, string> = {
    gnome: 'GNOME Shell, through a small extension that runs inside the desktop',
    kde: 'KDE Plasma, through a KWin script',
    wlroots: 'the Wayland compositor’s list of windows (Sway, Hyprland, river and others)',
    x11: 'the X11 window manager’s active window',
    windows: 'Windows’ foreground window',
    macos: 'macOS’s frontmost app',
    unsupported: 'nothing yet: this desktop is not one Jatayu can watch',
  }

  const BROWSERS: { id: string; label: string }[] = [
    { id: 'chrome', label: 'Chrome' },
    { id: 'firefox', label: 'Firefox' },
    { id: 'edge', label: 'Edge' },
    { id: 'brave', label: 'Brave' },
    { id: 'other', label: 'Other' },
  ]

  const KEEP: { days: number; label: string }[] = [
    { days: 0, label: 'Forever' },
    { days: 365, label: '1 year' },
    { days: 183, label: '6 months' },
    { days: 90, label: '90 days' },
    { days: 30, label: '30 days' },
  ]

  type Span = 'hour' | 'today' | 'all'
  const SPANS: { id: Span; label: string; words: string }[] = [
    { id: 'hour', label: 'The last hour', words: 'the last hour' },
    { id: 'today', label: 'Today', words: 'today' },
    { id: 'all', label: 'Everything', words: 'everything' },
  ]

  // ── this computer ─────────────────────────────────────────────────

  let installing = $state(false)
  async function install() {
    installing = true
    try {
      await screentime.installGnomeExtension()
    } finally {
      installing = false
    }
  }

  function renameDevice(input: HTMLInputElement) {
    const next = input.value.trim()
    if (!status) return
    if (next === '' || next === status.device) {
      input.value = status.device
      return
    }
    void screentime.setDevice(next)
  }

  let browser = $state('chrome')
  let clip = $state(true)
  let ask = $state(false)
  let connecting = $state(false)
  let connection = $state<BrowserConnection | null>(null)
  let copied = $state(false)
  let copiedTimer: ReturnType<typeof setTimeout> | null = null

  async function connect() {
    connecting = true
    try {
      connection = await screentime.connectBrowser(browser, { clip, ask })
      copied = false
    } finally {
      connecting = false
    }
  }

  async function copyCode() {
    if (!connection) return
    await navigator.clipboard.writeText(connection.code)
    copied = true
    if (copiedTimer) clearTimeout(copiedTimer)
    copiedTimer = setTimeout(() => (copied = false), 2000)
  }

  onDestroy(() => {
    if (copiedTimer) clearTimeout(copiedTimer)
    connection = null
  })

  // ── this phone ────────────────────────────────────────────────────

  const ps = $derived(phoneSync.status)
  const ios = $derived(ps?.platform === 'ios')

  /** Each thing the system may still have to allow: what the phone's own
   *  settings call it, what it is for, and what the button says -- "Open
   *  settings" where Android sends the person to a page of its settings,
   *  "Allow" where the system asks there and then. */
  const PERMISSIONS: Record<PhonePermission, { name: string; why: string; go: string }> = {
    usageAccess: {
      name: 'Usage access',
      why: 'Lets Jatayu see which app is in front.',
      go: 'Open settings',
    },
    overlay: {
      name: 'Display over other apps',
      why: 'Lets the guard cover an app that is out of time.',
      go: 'Open settings',
    },
    notifications: {
      name: 'Notifications',
      why: 'For the guard’s ongoing notice, which keeps it running.',
      go: 'Allow',
    },
    battery: {
      name: 'Battery use',
      why: 'Optional: leaves the guard out of battery saving, so Android does not stop it.',
      go: 'Open settings',
    },
    familyControls: {
      name: 'Screen Time access',
      why: 'Lets Screen Time share your app usage with Jatayu and keep your limits on this iPhone.',
      go: 'Allow',
    },
    health: {
      name: 'Health data',
      why: 'Lets Jatayu read what it sends to the Health app.',
      go: 'Allow',
    },
  }

  /** What app usage needs from the system on this kind of phone. */
  const usageNeed = $derived<PhonePermission>(ios ? 'familyControls' : 'usageAccess')
  /** Still missing, under the switch that needs it. Usage's comes first; the
   *  guard's list leaves out what is already asked for above it, since the
   *  two share usage access (and on an iPhone, Screen Time access). Battery
   *  is never among them: the guard runs without it, so it is offered on
   *  its own, below (`batteryOffer`). */
  const usageNeeds = $derived<PhonePermission[]>(
    ps?.usage.enabled && !ps.usage.permitted ? [usageNeed] : [],
  )
  const guardNeeds = $derived<PhonePermission[]>(
    ps?.guard.enabled
      ? ps.guard.missing.filter((p) => p !== 'battery' && !usageNeeds.includes(p))
      : [],
  )
  /** Android's battery saving, switched off for the guard: a suggestion,
   *  not a need. The guard runs without it, but a phone quick to stop work
   *  in the background may stop the guard too. Offered only once the guard
   *  has what it does need, so it never reads as one of those. */
  const batteryOffer = $derived(
    !!ps && ps.guard.enabled && ps.guard.permitted && ps.guard.missing.includes('battery'),
  )
  /** Android 15 and later keep these two off for an app installed from a
   *  file until "restricted settings" are allowed for it. */
  const restricted = $derived(
    !ios && [...usageNeeds, ...guardNeeds].some((p) => p === 'usageAccess' || p === 'overlay'),
  )
  /** When the phone last synced anything Screen time uses: its usage, or
   *  the limits handed to its guard. */
  const lastSent = $derived(
    [ps?.usage.lastAt, ps?.guard.lastAt]
      .filter((at): at is string => !!at)
      .sort()
      .at(-1),
  )
  const sends = $derived(!!ps && (ps.usage.enabled || ps.guard.enabled))

  /** What the guard is doing, in a sentence, and whether that is all well. */
  const guardState = $derived.by((): { words: string; good: boolean } | null => {
    if (!ps?.guard.enabled) return null
    const g = ps.guard
    // `permitted`, not an empty `missing`: the list holds battery too, which
    // the guard runs without.
    if (!g.permitted) {
      return { words: 'Not on yet: it needs what is listed above.', good: false }
    }
    if (!g.running) return { words: 'Not running.', good: false }
    if (g.limits === 0) {
      return {
        words: ios
          ? 'On, but no limit has apps chosen on this iPhone yet. Choose them for a limit below.'
          : 'On, but no limit names an app yet. Add apps to a limit below.',
        good: false,
      }
    }
    return { words: `Keeping ${plural(g.limits, 'limit')} on this phone.`, good: true }
  })

  /** Turn one of the two on or off. A refusal or a failure leaves it as it
   *  was, so the box shows what is true rather than the tap. */
  async function toggle(feature: PhoneFeatureName, input: HTMLInputElement) {
    await phoneSync.enable(feature, input.checked)
    input.checked = phoneSync.status?.[feature].enabled ?? false
  }

  /** Empty is allowed: the phone's own name, as the shell then files it. */
  function renamePhone(input: HTMLInputElement) {
    if (!ps) return
    const next = input.value.trim()
    if (next === ps.device) {
      input.value = ps.device
      return
    }
    void phoneSync.setDevice(next).then(() => {
      input.value = phoneSync.status?.device ?? next
    })
  }

  // ── for this vault ────────────────────────────────────────────────

  function save(patch: Partial<ScreenTimeSettings>) {
    if (!settings) return
    void screentime.saveSettings({ ...$state.snapshot(settings), ...patch })
  }

  function saveIdle(input: HTMLInputElement) {
    if (!settings) return
    const n = Math.round(Number(input.value))
    const idle = Number.isFinite(n) ? Math.min(60, Math.max(1, n)) : settings.idleMinutes
    input.value = String(idle)
    if (idle !== settings.idleMinutes) save({ idleMinutes: idle })
  }

  function saveBrowsers(input: HTMLInputElement) {
    if (!settings) return
    const list = input.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
    input.value = list.join(', ')
    if (list.join('\u0000') !== settings.browsers.join('\u0000')) save({ browsers: list })
  }

  const keepOptions = $derived(
    settings && !KEEP.some((k) => k.days === settings.titleDays)
      ? [...KEEP, { days: settings.titleDays, label: `${settings.titleDays} days` }]
      : KEEP,
  )

  let span = $state<Span>('hour')
  function deleteSpan() {
    const now = new Date()
    const to = new Date(now.getTime() + 60_000).toISOString()
    const from =
      span === 'hour'
        ? new Date(now.getTime() - 3_600_000).toISOString()
        : span === 'today'
          ? startOfDay(todayIso()).toISOString()
          : new Date(0).toISOString()
    const words = SPANS.find((s) => s.id === span)?.words ?? span
    screentime.deleteRange(from, to, words)
  }
</script>

{#snippet need(kind: PhonePermission)}
  {@const p = PERMISSIONS[kind]}
  <div class="need">
    <span class="need-words">
      <b>{p.name}</b>
      <small>{p.why}</small>
    </span>
    <!-- Named for the permission as well, so a screen reader can tell the
         buttons apart; the words shown come first, as they must. -->
    <button
      class="btn btn-outline"
      aria-label="{p.go}: {p.name}"
      disabled={phoneSync.busy}
      onclick={() => void phoneSync.permission(kind)}>{p.go}</button
    >
  </div>
{/snippet}

<div class="panes">
  <section aria-labelledby="st-here">
    <span class="eyebrow" id="st-here">{phoneSync.here ? 'This phone' : 'This computer'}</span>

    {#if phoneSync.here}
      {#if !ps}
        {#if phoneSync.error}
          <p class="error" role="alert">{phoneSync.error}</p>
          <div>
            <button
              class="btn btn-outline"
              disabled={phoneSync.busy}
              onclick={() => void phoneSync.load()}>Try again</button
            >
          </div>
        {:else}
          <Loading label="Asking this phone…" />
        {/if}
      {:else}
        {#if ps.note}<p class="hint">{ps.note}</p>{/if}

        <label class="check-row" class:disabled={!ps.usage.available}>
          <input
            type="checkbox"
            checked={ps.usage.enabled}
            disabled={!ps.usage.available || phoneSync.busy}
            onchange={(e) => void toggle('usage', e.currentTarget)}
          />
          <span>
            <b>Record this phone’s app usage</b>
            <small>
              {#if !ps.usage.available && ios}
                This iPhone cannot share its app usage: that needs iOS 26.4 or later, and a build of
                Jatayu allowed to read it.
              {:else if !ps.usage.available}
                This phone cannot share its app usage.
              {:else if ios}
                Screen Time’s record of the apps you used, hour by hour, sent to Screen time on the
                computer that holds your vault. iOS shares it only once you allow Jatayu to read it.
              {:else}
                Which app is in front and for how long, sent to Screen time on the computer that
                holds your vault. Android keeps about ten days of it, so a day with Jatayu closed is
                sent the next time it opens.
              {/if}
            </small>
          </span>
        </label>
        {#each usageNeeds as kind (kind)}{@render need(kind)}{/each}

        <label class="setting">
          <span>Called</span>
          <input
            value={ps.device}
            placeholder={ios ? 'iPhone' : 'phone'}
            maxlength="100"
            spellcheck="false"
            autocomplete="off"
            autocapitalize="off"
            enterkeyhint="done"
            onblur={(e) => renamePhone(e.currentTarget)}
            onkeydown={(e) => {
              if (e.key === 'Enter') e.currentTarget.blur()
            }}
          />
          <small class="hint">
            How this phone is named in Screen time, beside your computers. Left empty, it is the
            phone’s own name.
          </small>
        </label>

        <label class="check-row" class:disabled={!ps.guard.available}>
          <input
            type="checkbox"
            checked={ps.guard.enabled}
            disabled={!ps.guard.available || phoneSync.busy}
            onchange={(e) => void toggle('guard', e.currentTarget)}
          />
          <span>
            <b>Focus guard</b>
            <small>
              {#if !ps.guard.available && ios}
                This iPhone cannot keep your limits: that needs iOS 16 or later, and a build of
                Jatayu with its Screen Time extensions.
              {:else if !ps.guard.available}
                This phone cannot keep your limits.
              {:else if ios}
                Screen Time shields the apps you choose for each limit, below, even while Jatayu is
                closed. Sessions are not kept on an iPhone.
              {:else}
                Covers the apps your limits name, below: when one is out of time, a screen over it
                says why and when it opens again. Websites are left to the browser extension.
              {/if}
            </small>
          </span>
        </label>
        {#each guardNeeds as kind (kind)}{@render need(kind)}{/each}
        {#if restricted}
          <p class="hint small">
            Installed Jatayu from a file rather than a store? Android 15 and later keep usage access
            and display over other apps switched off for it until you allow restricted settings:
            open Settings → Apps → Jatayu, tap ⋮ at the top, and choose Allow restricted settings.
          </p>
        {/if}
        {#if guardState}
          <p class="state" class:good={guardState.good}>
            <Icon name={guardState.good ? 'tick' : 'info'} size={14} />
            {guardState.words}
          </p>
        {/if}
        {#if batteryOffer}{@render need('battery')}{/if}

        <div class="fact">
          <span class="fact-label">Sync</span>
          <p class="hint">
            {#if lastSent}
              Last synced {relativeTime(lastSent)}.
            {:else if sends}
              Not synced yet.
            {:else}
              Nothing is synced until app usage or the focus guard is on.
            {/if}
            Jatayu syncs when it opens, when it comes back to the front, and every ten minutes while it
            is open{#if !ios}, and with the focus guard on also while it waits behind other apps.
              Swiped away or after a restart, it syncs nothing until it is opened again, though the
              guard keeps your limits{/if}.
          </p>
          {#if ps.usage.lastError}
            <p class="error">App usage: {ps.usage.lastError}</p>
          {/if}
          {#if ps.guard.lastError}
            <p class="error">Focus guard: {ps.guard.lastError}</p>
          {/if}
          <div>
            <button
              class="btn btn-outline"
              disabled={phoneSync.busy || !sends}
              onclick={() => void phoneSync.sync()}
            >
              <Icon name="refresh" size={14} />
              {phoneSync.syncing ? 'Syncing…' : 'Sync now'}
            </button>
          </div>
        </div>

        {#if phoneSync.error}
          <p class="error" role="alert">{phoneSync.error}</p>
        {/if}
      {/if}
    {:else if !status}
      {#if screentime.statusError}
        <!-- The ask failed: this device has no recorder to ask (a phone, or a
             browser over web access), which is an answer, not a wait. -->
        <p class="hint">
          This device doesn’t record screen time. Recording is set up on the computer that holds
          your vault.
        </p>
      {:else}
        <Loading label="Asking this computer…" />
      {/if}
    {:else}
      <label class="check-row">
        <input
          type="checkbox"
          checked={status.tracking}
          onchange={(e) => void screentime.setTracking(e.currentTarget.checked)}
        />
        <span>
          <b>Record this computer’s screen time</b>
          <small>
            Counts the app or website in front of you, and only while you are using it: not a window
            behind another, not while the screen is locked, and not after a few minutes with no
            input. It only counts: a website is blocked only if you set a limit for it, below.
          </small>
        </span>
      </label>

      <label class="setting">
        <span>Called</span>
        <input
          value={status.device}
          placeholder="laptop"
          spellcheck="false"
          autocomplete="off"
          onblur={(e) => renameDevice(e.currentTarget)}
          onkeydown={(e) => {
            if (e.key === 'Enter') e.currentTarget.blur()
          }}
        />
        <small class="hint">How this computer is named in reports, beside your other devices.</small
        >
      </label>

      <div class="fact">
        <span class="fact-label">How it watches</span>
        <p class="hint">
          Through {BACKENDS[status.backend] ?? status.backend}.
          {#if status.note}<br />{status.note}{/if}
        </p>
      </div>

      {#if status.extension}
        {@const ext = status.extension}
        <div class="fact">
          <span class="fact-label">GNOME extension</span>
          {#if !ext.installed}
            <p class="hint">
              Not installed. GNOME shows the window in front only to code running inside the
              desktop, so a small extension does the watching and sends it here.
            </p>
            <div>
              <button class="btn btn-outline" disabled={installing} onclick={() => void install()}>
                {installing ? 'Installing…' : 'Install the GNOME extension'}
              </button>
            </div>
          {:else if ext.active}
            <p class="state good"><Icon name="tick" size={14} /> Working</p>
          {:else if ext.needsLogin}
            <p class="state">
              <Icon name="info" size={14} /> Installed. Log out and back in to start: GNOME loads a new
              extension at the next login.
            </p>
          {:else if !ext.enabled}
            <p class="state"><Icon name="alert" size={14} /> Installed but switched off.</p>
            <div>
              <button class="btn btn-outline" disabled={installing} onclick={() => void install()}>
                {installing ? 'Turning it on…' : 'Turn it on'}
              </button>
            </div>
          {:else}
            <p class="state">
              <Icon name="info" size={14} /> Installed and switched on, but not heard from in the last
              two minutes.
            </p>
          {/if}
        </div>
      {/if}

      <div class="fact">
        <span class="fact-label">Browsers</span>
        <p class="hint">
          A browser extension counts each website as its own app, but only the tab in front, in the
          browser window in front.
        </p>
        {#if status.clients.filter((c) => c.collector !== 'gnome').length > 0}
          <ul class="clients">
            {#each status.clients.filter((c) => c.collector !== 'gnome') as c (c.collector)}
              <li>
                <Icon name="globe" size={14} />
                <span class="client-name">{c.collector}</span>
                <span class="client-seen">heard from {relativeTime(c.lastSeen)}</span>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="hint">None connected yet.</p>
        {/if}

        <label class="check-row">
          <input type="checkbox" bind:checked={clip} disabled={connecting} />
          <span>
            <b>Save links and pages to Jatayu</b>
            <small>The extension can add a link to your Library or a page to your notes.</small>
          </span>
        </label>
        <label class="check-row">
          <input type="checkbox" bind:checked={ask} disabled={connecting} />
          <span>
            <b>Ask the assistant about pages</b>
            <small>
              The assistant in the browser can read your notes, tasks, calendar and mail to answer,
              but not money, health, files or screen time. It never changes anything and does not go
              on the web. Anyone using this browser profile could ask it.
            </small>
          </span>
        </label>

        <div class="connect">
          <select bind:value={browser} aria-label="Browser" disabled={connecting}>
            {#each BROWSERS as b (b.id)}
              <option value={b.id}>{b.label}</option>
            {/each}
          </select>
          <button class="btn btn-outline" disabled={connecting} onclick={() => void connect()}>
            {connecting ? 'Connecting…' : 'Connect a browser'}
          </button>
        </div>

        {#if connection}
          <div class="code">
            <p class="hint">
              Add the Jatayu browser extension to your browser — it is in the <code
                >extensions/browser</code
              >
              folder of the app — then open its options and paste this code. You will only see the code
              once.
            </p>
            <div class="code-row">
              <input
                class="code-text"
                readonly
                value={connection.code}
                aria-label="Connection code"
                onfocus={(e) => e.currentTarget.select()}
              />
              <button class="btn btn-outline" onclick={() => void copyCode()}>
                <Icon name="copy" size={14} />
                {copied ? 'Copied' : 'Copy'}
              </button>
            </div>
            <p class="hint small">
              It sends to <code>{connection.endpoint}</code> as {connection.device}.
            </p>
          </div>
        {/if}
      </div>

      <div class="fact">
        <span class="fact-label">Listening</span>
        <p class="hint">
          {#if status.listening}
            Extensions send to <code>{status.listening}</code>.
          {:else}
            Not listening for extensions just now.
          {/if}
          {#if status.lastSent}
            This computer’s own time last reached the vault {relativeTime(status.lastSent)}.
          {/if}
        </p>
        {#if status.lastError}
          <p class="error">Could not send: {status.lastError}</p>
        {/if}
      </div>
    {/if}
  </section>

  <section aria-labelledby="st-vault">
    <span class="eyebrow" id="st-vault">For this vault</span>

    {#if !settings}
      <Loading />
    {:else}
      <label class="row-setting">
        <span>
          <b>Stop counting after</b>
          <small
            >Minutes with no keyboard or mouse. A video playing in the tab in front still counts.</small
          >
        </span>
        <span class="with-unit">
          <input
            type="number"
            min="1"
            max="60"
            value={settings.idleMinutes}
            onchange={(e) => saveIdle(e.currentTarget)}
          />
          min
        </span>
      </label>

      <label class="check-row">
        <input
          type="checkbox"
          checked={settings.keepTitles}
          onchange={(e) => save({ keepTitles: e.currentTarget.checked })}
        />
        <span>
          <b>Keep window titles</b>
          <small>
            A page’s or a document’s title, shown on the timeline. Off, only the app or the site is
            kept.
          </small>
        </span>
      </label>

      <label class="row-setting">
        <span>
          <b>Keep titles for</b>
          <small>
            Older titles are cleared from the timeline. The time itself is always kept, so reports
            and goals keep their history.
          </small>
        </span>
        <select
          value={settings.titleDays}
          onchange={(e) => save({ titleDays: Number(e.currentTarget.value) })}
        >
          {#each keepOptions as k (k.days)}
            <option value={k.days}>{k.label}</option>
          {/each}
        </select>
      </label>

      <label class="setting">
        <span>Also browsers</span>
        <input
          value={settings.browsers.join(', ')}
          placeholder="e.g. vivaldi, librewolf"
          spellcheck="false"
          autocomplete="off"
          onblur={(e) => saveBrowsers(e.currentTarget)}
          onkeydown={(e) => {
            if (e.key === 'Enter') e.currentTarget.blur()
          }}
        />
        <small class="hint">
          App ids that are web browsers, beyond the ones already known, separated by commas. Their
          time is split by the sites the browser extension reports.
        </small>
      </label>

      <div class="fact">
        <span class="fact-label" id="st-limits">Limits</span>
        <SiteLimitsEditor />
      </div>

      <div class="danger-zone">
        <span>
          <b>Delete screen time</b>
          <small>Everything recorded in the stretch you choose, on every device.</small>
        </span>
        <span class="delete">
          <select bind:value={span} aria-label="What to delete">
            {#each SPANS as s (s.id)}
              <option value={s.id}>{s.label}</option>
            {/each}
          </select>
          <button class="btn btn-ghost-danger btn-outline" onclick={deleteSpan}>Delete…</button>
        </span>
      </div>
    {/if}
  </section>
</div>

<style>
  .panes {
    display: flex;
    flex-direction: column;
    gap: var(--sp-8);
    min-width: 0;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
    min-width: 0;
  }

  .hint {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-subtle);
    overflow-wrap: anywhere;
  }
  .hint.small {
    font-size: var(--text-xs);
  }
  .error {
    margin: 0;
  }
  code {
    font-size: var(--text-xs);
    padding: 1px 4px;
    border-radius: 4px;
    background: var(--bg-sunken);
    color: var(--fg-muted);
  }

  .row-setting > span:first-child,
  .danger-zone > span:first-child {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .row-setting b,
  .danger-zone b {
    font-size: var(--text-base);
    font-weight: 600;
  }
  .row-setting small,
  .danger-zone small {
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-subtle);
  }

  .setting {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }
  .setting > span,
  .fact-label {
    font-size: var(--text-sm);
    font-weight: 550;
    color: var(--fg-muted);
  }

  .row-setting,
  .danger-zone {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-4);
    min-width: 0;
  }
  .danger-zone {
    padding-top: var(--sp-4);
    border-top: 1px solid var(--border);
  }

  .fact {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }

  input:not([type='checkbox']),
  select {
    min-width: 0;
    padding: var(--sp-2) var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
    color: var(--fg);
    font: inherit;
    font-size: var(--text-base);
    user-select: text;
  }
  input:not([type='checkbox']):focus,
  select:focus {
    outline: none;
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in oklab, var(--accent) 16%, transparent);
  }
  .setting input {
    width: 100%;
    max-width: 24rem;
  }
  .with-unit {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }
  .with-unit input {
    width: 5rem;
    text-align: right;
  }
  .row-setting select {
    flex: none;
  }

  .state {
    display: flex;
    align-items: baseline;
    gap: var(--sp-2);
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-muted);
  }
  .state :global(svg) {
    translate: 0 2px;
  }
  .state.good {
    color: var(--fg);
    font-weight: 550;
  }

  .clients {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .clients li {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  .client-name {
    color: var(--fg);
    font-weight: 550;
    text-transform: capitalize;
  }
  .client-seen {
    color: var(--fg-faint);
    font-size: var(--text-xs);
  }

  .connect,
  .delete,
  .code-row {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    min-width: 0;
  }
  .delete {
    flex: none;
  }

  .code {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-sunken);
  }
  .code-text {
    flex: 1;
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }

  /* Something the phone's system still has to allow: what it is and why,
     and the button that goes to it, which drops under the words when the
     screen is too narrow for both. */
  .need {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-2) var(--sp-4);
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-sunken);
    min-width: 0;
  }
  .need-words {
    display: flex;
    flex: 1 1 12rem;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .need-words b {
    font-size: var(--text-base);
    font-weight: 600;
  }
  .need-words small {
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-subtle);
  }
  .need .btn {
    flex: none;
  }
</style>
