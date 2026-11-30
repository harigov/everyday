<script lang="ts">
  // The whole conversation in one place, so the wizard's step and Settings'
  // sheet are the same thing in two frames: the interview, a draft, the review.
  //
  // The answers are kept the moment the interview ends, before the model is
  // asked anything, so a slow or failing model never costs what was typed. The
  // draft comes from the Medium model when it can be asked, and from the
  // person's own words (`composeDraft`) when it cannot or fails; which one
  // happened is said in a single quiet line, never as an error.

  import { api } from '../../lib/api'
  import { composeDraft } from '../../lib/interview'
  import { models } from '../../lib/models.svelte'
  import { onboarding } from '../../lib/onboarding.svelte'
  import type { InterviewAnswers, InterviewDraft } from '../../lib/types'
  import type { Applied } from './apply'
  import Interview from './Interview.svelte'
  import InterviewReview from './InterviewReview.svelte'

  let {
    mode = 'wizard',
    onapplied,
    ondone,
    oncancel,
  }: {
    mode?: 'wizard' | 'settings'
    onapplied?: (results: Applied[]) => void
    /** After the results: the person pressed Continue. */
    ondone: () => void
    /** A way out from the first question, where the frame has one. */
    oncancel?: () => void
  } = $props()

  void models.load()

  let phase = $state<'asking' | 'drafting' | 'review'>('asking')
  let answers = $state<InterviewAnswers>(onboarding.answers)
  let draft = $state<InterviewDraft | null>(null)
  let how = $state('')

  async function interviewed(done: InterviewAnswers) {
    answers = done
    // Kept before drafting, so nothing typed is lost to a failure after this.
    try {
      await onboarding.saveAnswers(done)
    } catch {
      // Said by the store (`onboarding.error`); the interview carries on.
    }
    if (models.usable('medium')) {
      phase = 'drafting'
      try {
        draft = await api.draftInterview(done)
        how =
          'Written by your Medium model from what you told me. Read it through; it is yours to change.'
      } catch {
        draft = composeDraft(done)
        how = 'The model could not be reached, so this is made from your own words.'
      }
    } else {
      draft = composeDraft(done)
      how = 'No model is set up yet, so this is made from your own words.'
    }
    phase = 'review'
  }
</script>

{#if phase === 'asking'}
  <Interview
    {answers}
    onfinish={(a: InterviewAnswers) => void interviewed(a)}
    {oncancel}
    finishLabel="That's all"
  />
{:else if phase === 'drafting'}
  <p class="hint" role="status">Writing your assistant's soul…</p>
{:else if draft}
  <p class="hint how">{how}</p>
  <InterviewReview
    {draft}
    {answers}
    {mode}
    {onapplied}
    {ondone}
    onback={() => (phase = 'asking')}
  />
{/if}

<style>
  .how {
    margin: 0 0 var(--sp-3);
  }
</style>
