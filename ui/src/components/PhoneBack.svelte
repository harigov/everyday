<script lang="ts">
  // The way back from a layer that covers the top bar on a phone -- a viewer's
  // panel. Put it first in the layer's own header. Anything opened under the
  // top bar has its way back there instead: `back` in `lib/topbar.ts`.
  // `label` names where it goes back to, when the screen would not otherwise
  // say.

  import { phone } from '../lib/phone.svelte'
  import Icon from './Icon.svelte'

  interface Props {
    onclick: () => void
    label?: string
  }
  let { onclick, label }: Props = $props()
</script>

{#if phone.on}
  <button class="phone-back" {onclick} aria-label={label ? `Back to ${label}` : 'Back'}>
    <span class="chevron"><Icon name="chevron" size={20} weight={2} /></span>
    {#if label}<span class="label">{label}</span>{/if}
  </button>
{/if}

<style>
  .phone-back {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 2px;
    min-width: 44px;
    height: 44px;
    padding: 0 var(--sp-2) 0 var(--sp-1);
    border-radius: var(--radius);
    color: var(--accent);
    font-weight: 600;
  }
  .phone-back:active {
    background: var(--bg-hover);
  }
  .chevron {
    display: grid;
    rotate: 180deg;
  }
  .label {
    max-width: 40vw;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
</style>
