<script lang="ts">
  // Getting to know you: the interview, a draft of the soul and the rest, and
  // the review that writes it. The conversation itself is `InterviewFlow`, the
  // same one Settings' "Help me write this" opens in a sheet; this is only its
  // frame in the wizard. Skipping leaves the step on the "Finish setting up"
  // card, and nothing typed is lost either way: the answers are kept when the
  // interview ends.

  import type { StepProps } from '../../lib/onboarding.svelte'
  import InterviewFlow from '../interview/InterviewFlow.svelte'

  let { done }: StepProps = $props()
</script>

<section class="step">
  <p class="hint">
    A few questions, so I can be yours from the first day. Every one can be skipped, and everything
    I set up from your answers can be changed later.
  </p>
  <!-- "Skip this step" is the wizard's own, under every step. -->
  <InterviewFlow mode="wizard" ondone={() => void done()} />
</section>

<style>
  .step {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
  }
</style>
