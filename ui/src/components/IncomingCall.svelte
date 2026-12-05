<!--
  A call ringing: Jatayu is calling, about what, Answer or Decline. Over
  everything, the whole window on a phone, while `calls.ringing` holds one --
  see `lib/calls.svelte.ts`. Answering opens voice mode in the call's
  conversation; it is a tap because a browser only lets a page start sound
  from one.

  Nothing closes it but the two buttons (or the call ending elsewhere): a
  stray tap on the backdrop must not decline a call.
-->
<script lang="ts">
  import { calls } from '../lib/calls.svelte'
  import { focusOnMount } from '../lib/focus'
  import { app } from '../lib/state.svelte'
  import Logo from './Logo.svelte'

  const NAME = 'Jatayu'
</script>

{#if app.screen === 'main' && calls.ringing}
  <div class="call-scrim">
    <div class="call" role="alertdialog" aria-modal="true" aria-labelledby="call-title">
      <div class="call-mark" aria-hidden="true"><Logo size={56} /></div>
      <h2 id="call-title" class="call-title">{NAME} is calling</h2>
      {#if calls.ringing.title}
        <p class="call-about">{calls.ringing.title}</p>
      {/if}
      <div class="call-actions">
        <button
          class="btn btn-danger call-btn"
          disabled={calls.answering}
          onclick={() => void calls.decline()}>Decline</button
        >
        <button
          class="btn btn-primary call-btn"
          use:focusOnMount
          disabled={calls.answering}
          onclick={() => void calls.answer()}>{calls.answering ? 'Answering…' : 'Answer'}</button
        >
      </div>
    </div>
  </div>
{:else if app.screen === 'main' && calls.error}
  <div class="call-note" role="status">
    <span>{calls.error}</span>
    <button class="btn btn-outline btn-sm" onclick={() => calls.dismiss()}>OK</button>
  </div>
{/if}

<style>
  .call-scrim {
    position: fixed;
    inset: 0;
    z-index: 95;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--bg, #000) 70%, transparent);
    padding: max(16px, env(safe-area-inset-top)) 16px max(16px, env(safe-area-inset-bottom));
  }
  .call {
    width: min(360px, 100%);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 28px 22px 22px;
    border-radius: 18px;
    background: var(--surface);
    color: var(--fg);
    box-shadow: 0 10px 40px rgb(0 0 0 / 0.35);
    text-align: center;
  }
  .call-mark {
    animation: ring 1.6s ease-in-out infinite;
  }
  .call-title {
    margin: 6px 0 0;
    font-size: var(--text-lg, 1.25rem);
    font-weight: 640;
  }
  .call-about {
    margin: 0;
    color: var(--fg-muted);
    overflow-wrap: anywhere;
  }
  .call-actions {
    display: flex;
    gap: 12px;
    width: 100%;
    margin-top: 14px;
  }
  .call-btn {
    flex: 1;
    min-height: 48px;
    font-size: var(--text-md, 1rem);
  }
  .call-note {
    position: fixed;
    left: 50%;
    bottom: max(16px, env(safe-area-inset-bottom));
    transform: translateX(-50%);
    z-index: 95;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 8px 8px 14px;
    border-radius: 12px;
    background: var(--surface);
    color: var(--fg);
    box-shadow: 0 6px 24px rgb(0 0 0 / 0.25);
  }
  @keyframes ring {
    0%,
    100% {
      transform: scale(1);
    }
    50% {
      transform: scale(1.08);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .call-mark {
      animation: none;
    }
  }
</style>
