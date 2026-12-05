<!--
  Settings → Notices → How you're reached → Your phone: notifications from
  the web app on a phone's home screen (or any browser), and the list of
  phones and browsers that get them. See `lib/push.svelte.ts`.

  Turning them on is a button only in the web app, which is what can hold a
  push subscription; the desktop and phone apps show the list, and can
  remove one or send it a test.
-->
<script lang="ts">
  import { onMount } from 'svelte'
  import { isWeb } from '../lib/api'
  import { relativeTime } from '../lib/format'
  import { push } from '../lib/push.svelte'

  onMount(() => void push.load())
</script>

<section>
  <h3 class="eyebrow">Your phone</h3>
  <p class="hint">
    With the web app on your phone’s Home Screen, Jatayu can send it notifications -- through
    Apple’s or Google’s push service, sealed so that only your phone can read them -- and ring it
    when it needs to talk. What reaches this computer reaches your phone too while you are away from
    the desk.
  </p>

  {#if isWeb}
    {#if push.needsHomeScreen}
      <p class="note">
        On an iPhone or iPad, notifications work only in the app added to the Home Screen: tap
        Share, then <b>Add to Home Screen</b>, and open Jatayu from there.
      </p>
    {:else if !push.supported}
      <p class="note">This browser cannot take notifications from the web app.</p>
    {:else if push.on}
      <div class="row">
        <span class="state">Notifications are on for this device.</span>
        <button
          class="btn btn-sm"
          disabled={push.busy}
          onclick={() => void push.test(push.thisId ?? undefined)}>Send a test</button
        >
        <button
          class="btn btn-sm btn-outline"
          disabled={push.busy}
          onclick={() => void push.disable()}>Turn off</button
        >
      </div>
    {:else}
      <div class="row">
        <button class="btn btn-primary" disabled={push.busy} onclick={() => void push.enable()}
          >{push.busy ? 'Turning on…' : 'Turn on notifications for this device'}</button
        >
      </div>
    {/if}
  {/if}

  {#if push.error}<p class="error" role="alert">{push.error}</p>{/if}
  {#if push.sent}<p class="said" role="status">{push.sent}</p>{/if}

  {#if push.phones.length > 0}
    <ul class="phones">
      {#each push.phones as phone (phone.id)}
        <li>
          <span class="name">
            {phone.label}{#if phone.id === push.thisId}<small> (this one)</small>{/if}
          </span>
          <small class="when">
            {phone.lastOk ? `last reached ${relativeTime(phone.lastOk)}` : 'not reached yet'}
          </small>
          <button class="btn btn-sm btn-outline" onclick={() => void push.test(phone.id)}
            >Test</button
          >
          <button class="btn btn-sm btn-outline" onclick={() => void push.remove(phone.id)}
            >Remove</button
          >
        </li>
      {/each}
    </ul>
  {:else if !isWeb}
    <p class="hint">
      No phone has them yet. Open Jatayu in your phone’s browser over your tailnet, add it to the
      Home Screen, and turn them on in this same place there.
    </p>
  {/if}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2);
  }
  .state {
    margin-right: auto;
  }
  .note,
  .said {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .error {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--danger);
  }
  .phones {
    display: grid;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .phones li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2);
  }
  .name {
    font-weight: 560;
  }
  .when {
    margin-right: auto;
    color: var(--fg-muted);
  }
</style>
