<script lang="ts">
  // The Money app's main pane: a heading, the month it is looking at, and
  // whichever of the six panes the sidebar has chosen -- with a
  // transaction's detail as a rail on the right when one is open.
  //
  // The heading is drawn here once for every pane, so moving between them
  // never moves the title or the month: the Overview, the list, the Budget
  // and the Reports all look at one month, and the arrows beside the title
  // step it for all four. Accounts and Rules are not about a month and show
  // no arrows.
  //
  // Until there is anything at all -- no bank, no account -- the panes that
  // would only be empty say how to start instead. Budget, Accounts and Rules
  // stay reachable: categories and budgets can be set before the first
  // transaction arrives.

  import { untrack } from 'svelte'
  import { money, type MoneyView as Pane } from '../lib/money.svelte'
  import { formatMoney, monthLabel, thisMonth } from '../lib/money'
  import { plural } from '../lib/format'
  import { SEP, type MenuItem } from '../lib/menu'
  import { details, phone } from '../lib/phone.svelte'
  import { inTopBar } from '../lib/topbar.svelte'
  import EmptyState from './EmptyState.svelte'
  import Icon from './Icon.svelte'
  import MoneyAccounts from './MoneyAccounts.svelte'
  import MoneyBudget from './MoneyBudget.svelte'
  import MoneyConnect from './MoneyConnect.svelte'
  import MoneyImport from './MoneyImport.svelte'
  import MoneyOverview from './MoneyOverview.svelte'
  import MoneyReports from './MoneyReports.svelte'
  import MoneyRules from './MoneyRules.svelte'
  import MoneyTransactions from './MoneyTransactions.svelte'
  import MoneyTxnDetail from './MoneyTxnDetail.svelte'

  // Loaded when the view appears rather than when the store is imported, so
  // a vault whose owner never opens Money never reads a bank. `ready` is the
  // view's own: the lists are empty before they load as well as after, and
  // "connect a bank" for the length of one read is a flash of the wrong
  // sentence.
  let ready = $state(false)
  void money.start().finally(() => (ready = true))

  let importing = $state(false)

  const nothing = $derived(ready && money.links.length === 0 && money.accounts.length === 0)
  const view = $derived(money.view)
  const blank = $derived(
    nothing && (view === 'overview' || view === 'transactions' || view === 'reports'),
  )
  const monthly = $derived(view !== 'accounts' && view !== 'rules')
  const month = $derived(money.month || thisMonth())
  const atNow = $derived(month >= thisMonth())
  const openTxn = $derived(view === 'transactions' ? money.txn : null)
  const keysMissing = $derived(money.plaid !== null && !money.plaid.configured)

  // A phone shows the transaction opened from the list over the list, with a
  // way back (see `details`). Whichever way it came open -- a tap on a row, one
  // just typed in -- it is shown over the list, and going back -- the button,
  // Android's -- closes it in the store too.
  let wasOver = false
  $effect(() => {
    const over = details.isOpen('money')
    untrack(() => {
      if (wasOver && !over && money.openId !== null) money.open(null)
    })
    wasOver = over
  })
  $effect(() => {
    const id = money.openId
    untrack(() => {
      if (!phone.on) return
      if (id !== null) details.open('money')
      else details.close('money')
    })
  })
  const covered = $derived(openTxn !== null && details.isOpen('money'))

  const TITLES: Record<Pane, string> = {
    overview: 'Overview',
    transactions: 'Transactions',
    budget: 'Budget',
    reports: 'Reports',
    accounts: 'Accounts',
    rules: 'Rules',
  }

  /** The pane's name; the list is named for what it is narrowed to. */
  const title = $derived.by(() => {
    if (view !== 'transactions') return TITLES[view]
    const account = money.accountById(money.accountFilter)
    if (account) return account.name
    const filter = money.categoryFilter
    if (filter === 'none') return 'No category'
    if (filter) return money.categoryById(filter)?.name ?? TITLES.transactions
    return TITLES.transactions
  })

  const sub = $derived.by(() => {
    const currency = money.mainCurrency
    switch (view) {
      case 'transactions': {
        const page = money.page
        if (!page) return ''
        const sums = page.sums
          .filter((s) => s.amount !== 0)
          .map((s) => formatMoney(s.amount, s.currency, { sign: true }))
        return [plural(page.total, 'transaction'), ...sums].join(' · ')
      }
      case 'budget': {
        const s = money.summary
        if (!s) return ''
        return s.budgeted > 0
          ? `${formatMoney(Math.abs(s.spending), currency)} spent of ${formatMoney(s.budgeted, currency)} budgeted`
          : `${formatMoney(Math.abs(s.spending), currency)} spent`
      }
      case 'accounts': {
        const banks = money.links.length
        const accounts = money.accounts.length
        return banks > 0
          ? `${plural(banks, 'bank')} · ${plural(accounts, 'account')}`
          : plural(accounts, 'account')
      }
      case 'overview': {
        const n = money.accounts.length
        return n > 0 ? `Across ${plural(n, 'account')}` : ''
      }
      case 'rules':
        return money.rules.length > 0 ? plural(money.rules.length, 'rule') : ''
      case 'reports':
        return 'The last twelve months'
      default:
        return ''
    }
  })

  // ── A phone's top bar ────────────────────────────────────────────────
  //
  // The heading, the month and the sync button are the top bar's on a phone,
  // for every pane. A pane with a button of its own (a new rule, a new
  // category) adds it with `alsoInTopBar` rather than drawing a header.

  const accountItems = (): MenuItem[] => [
    {
      label: 'All accounts',
      checked: money.accountFilter === null,
      run: () => void money.setAccount(null),
    },
    ...money.visibleAccounts.map((a) => ({
      label: `${a.name}${a.mask ? ` ··${a.mask}` : ''}`,
      checked: money.accountFilter === a.id,
      run: () => void money.setAccount(a.id),
    })),
  ]

  const categoryItems = (): MenuItem[] => {
    const groups = new Map<string, MenuItem[]>()
    for (const c of money.activeCategories) {
      const heading = c.group.trim() || 'Other'
      const rows = groups.get(heading) ?? []
      rows.push({
        label: c.name,
        checked: money.categoryFilter === c.id,
        run: () => void money.setCategory(c.id),
      })
      groups.set(heading, rows)
    }
    return [
      {
        label: 'Any category',
        checked: money.categoryFilter === null,
        run: () => void money.setCategory(null),
      },
      {
        label: 'No category',
        checked: money.categoryFilter === 'none',
        run: () => void money.setCategory('none'),
      },
      SEP,
      ...[...groups].map(([label, items]) => ({ label, items })),
    ]
  }

  const narrowing = $derived(
    [
      money.accountById(money.accountFilter)?.name,
      money.categoryFilter === 'none'
        ? 'No category'
        : money.categoryFilter
          ? money.categoryById(money.categoryFilter)?.name
          : undefined,
      money.query.trim() ? `“${money.query.trim()}”` : undefined,
    ].filter((n): n is string => !!n),
  )

  const filterMenu = (): MenuItem[] => [
    {
      label: 'Account',
      icon: 'wallet',
      checked: money.accountFilter !== null,
      items: accountItems(),
    },
    {
      label: 'Category',
      icon: 'tag',
      checked: money.categoryFilter !== null,
      items: categoryItems(),
    },
    SEP,
    {
      label: 'Clear the filters',
      icon: 'close',
      disabled: narrowing.length === 0,
      run: () => {
        if (money.query.trim() !== '') money.setQuery('')
        if (money.categoryFilter !== null) void money.setCategory(null)
        if (money.accountFilter !== null) void money.setAccount(null)
      },
    },
  ]

  /** "Nov 2026": the bar has little room for the long name. */
  const shortMonth = $derived(
    new Date(`${month}-01T00:00:00`).toLocaleDateString(undefined, {
      month: 'short',
      year: 'numeric',
    }),
  )

  /** The pane's own line: what it counts, after the month where it has one. */
  const barDetail = $derived.by(() => {
    if (view !== 'transactions') return [monthly ? shortMonth : '', sub].filter(Boolean).join(' · ')
    const page = money.page
    const sums = (page?.sums ?? [])
      .filter((s) => s.amount !== 0)
      .map((s) => formatMoney(s.amount, s.currency, { sign: true }))
    return [shortMonth, ...narrowing, page ? String(page.total) : '', ...sums]
      .filter(Boolean)
      .join(' · ')
  })

  // A transaction opened over the list, and the ticked rows, have bars of
  // their own: `MoneyTxnDetail` and `MoneyTransactions`.
  inTopBar(() => ({
    title: TITLES[view],
    detail: blank ? undefined : barDetail,
    step:
      monthly && !blank
        ? {
            prev: { label: 'The month before', run: () => void money.shiftMonth(-1) },
            next: {
              label: 'The month after',
              run: () => void money.shiftMonth(1),
              disabled: atNow,
            },
          }
        : undefined,
    actions: blank
      ? []
      : [
          view === 'transactions' &&
            money.visibleAccounts.some((a) => !a.linkId) && {
              id: 'add',
              label: 'Add',
              icon: 'plus',
              primary: true,
              run: () => money.openAdd(),
            },
          view === 'transactions' && {
            id: 'filter',
            label: 'Filter',
            icon: 'filter',
            on: narrowing.length > 0,
            menu: filterMenu,
          },
          money.links.length > 0 && {
            id: 'sync',
            label: money.syncing ? 'Syncing' : 'Sync every bank now',
            icon: 'refresh',
            busy: money.syncing,
            disabled: money.syncing,
            run: () => void money.syncNow(),
          },
          monthly &&
            !atNow && {
              id: 'now',
              label: 'This month',
              icon: 'calendar',
              run: () => void money.setMonth(thisMonth()),
            },
        ],
  }))

  function connect() {
    if (keysMissing) money.setView('accounts')
    else void money.connectBank()
  }
</script>

<main
  class="money"
  class:covered
  class:card-page={view === 'overview' || view === 'reports' || view === 'accounts'}
  style:--tint={money.accent}
>
  <div class="pane">
    <!-- A phone has these in its top bar: `inTopBar`, above. -->
    {#if !phone.on}
      <header class="top">
        <div class="pane-titles">
          <h1 class="pane-title">{title}</h1>
          <!-- Always drawn, even when empty, so a one-line title does not sit
               lower than a two-line one as the panes change. -->
          {#if !blank}<span class="pane-sub">{sub || '\u00a0'}</span>{/if}
        </div>

        <div class="tools">
          {#if monthly && !blank}
            <div class="months" role="group" aria-label="Month">
              <button
                class="step"
                aria-label="The month before"
                title="The month before (←)"
                onclick={() => void money.shiftMonth(-1)}
              >
                <span class="back"><Icon name="chevron" size={13} /></span>
              </button>
              <button
                class="month"
                title={atNow ? monthLabel(month) : 'Back to this month (T)'}
                disabled={atNow}
                onclick={() => void money.setMonth(thisMonth())}
              >
                {monthLabel(month)}
              </button>
              <button
                class="step"
                aria-label="The month after"
                title="The month after (→)"
                disabled={atNow}
                onclick={() => void money.shiftMonth(1)}
              >
                <Icon name="chevron" size={13} />
              </button>
            </div>
          {/if}
          {#if money.links.length > 0}
            <button
              class="round"
              class:spinning={money.syncing}
              title={money.syncing ? 'Syncing…' : 'Sync every bank now (R)'}
              aria-label={money.syncing ? 'Syncing' : 'Sync every bank now'}
              aria-busy={money.syncing}
              disabled={money.syncing}
              onclick={() => void money.syncNow()}
            >
              <Icon name="refresh" size={16} />
            </button>
          {/if}
        </div>
      </header>
    {/if}

    {#if blank}
      <EmptyState lead="Connect a bank or import a file.">
        {#snippet icon()}<Icon name="landmark" size={30} weight={1.3} />{/snippet}
        {#snippet note()}
          {#if keysMissing}
            Banks are connected through Plaid, with keys from your own Plaid account — add them
            under Settings → Money first. A statement downloaded from your bank (OFX, QFX or CSV)
            can be imported without them.
          {:else}
            Transactions from a connected bank arrive by themselves. Or keep an account by hand and
            import the statements your bank lets you download. Everything stays in this vault.
          {/if}
        {/snippet}
        {#snippet action()}
          <div class="actions">
            <button class="btn btn-primary" disabled={money.linking !== null} onclick={connect}>
              {keysMissing ? 'Set up a bank' : 'Connect a bank'}
            </button>
            <button class="btn" onclick={() => (importing = true)}>Import a file</button>
          </div>
        {/snippet}
      </EmptyState>
    {:else if view === 'overview'}
      <MoneyOverview />
    {:else if view === 'transactions'}
      <MoneyTransactions />
    {:else if view === 'budget'}
      <MoneyBudget />
    {:else if view === 'reports'}
      <MoneyReports />
    {:else if view === 'accounts'}
      <MoneyAccounts />
    {:else if view === 'rules'}
      <MoneyRules />
    {/if}

    <!-- What the last thing done came to: a sync, an import, rules run, a
         bank connected. The store clears it on the next move. -->
    {#if money.note}
      <p class="note" role="status">{money.note}</p>
    {/if}
  </div>

  {#if openTxn}
    <MoneyTxnDetail txn={openTxn} />
  {/if}
</main>

<!-- The sign-in in flight, over whichever pane started it. -->
<MoneyConnect />

{#if importing}
  <MoneyImport onclose={() => (importing = false)} />
{/if}

<style>
  .money {
    /* As tall as the stage by a stated height, not stretched: see
       `.shell-stage` in app.css. */
    height: 100%;
    flex: 1;
    min-width: 0;
    display: flex;
  }
  .pane {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
    height: var(--header-h);
    padding: 0 var(--sp-4) 0 var(--sp-6);
    flex: none;
  }

  .tools {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }

  /* The month, between its two arrows, in the same rounded track as the
     filter chips so it reads as one control. */
  .months {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 2px;
    border-radius: var(--radius-pill);
    background: var(--bg-sunken);
  }
  .step {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    color: var(--fg-subtle);
  }
  .step:hover:not(:disabled) {
    background: var(--bg-raised);
    color: var(--fg);
  }
  .step:disabled {
    opacity: 0.35;
  }
  .back {
    display: grid;
    place-items: center;
    rotate: 180deg;
  }
  .month {
    min-width: 8.5em;
    height: 26px;
    padding: 0 var(--sp-2);
    border-radius: var(--radius-pill);
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--fg);
    font-variant-numeric: tabular-nums;
  }
  .month:hover:not(:disabled) {
    background: var(--bg-raised);
  }
  .month:disabled {
    cursor: default;
  }

  .round {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 50%;
    color: var(--fg-muted);
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  .round:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .round:disabled {
    opacity: 0.6;
  }
  /* A sync in progress: the icon turns, the button stays put. Stopped under
     reduced motion; the title still says "Syncing…". */
  .round.spinning :global(svg) {
    animation: ky-spin 1s linear infinite;
  }
  @media (prefers-reduced-motion: reduce) {
    .round.spinning :global(svg) {
      animation: none;
    }
  }

  .note {
    flex: none;
    margin: 0;
    padding: var(--sp-2) var(--sp-6);
    border-top: 1px solid var(--border);
    font-size: var(--text-xs);
    color: var(--fg-subtle);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--sp-2);
  }

  /* ── A phone ──────────────────────────────────────────────────────────
     A transaction opened is a page laid over the list (which keeps its
     place, out of sight under it). */
  :global([data-phone]) .money {
    position: relative;
  }
  :global([data-phone]) .money.covered .pane {
    visibility: hidden;
  }
  :global([data-phone]) .money > :global(.detail) {
    position: absolute;
    inset: 0;
    z-index: 3;
    width: auto;
  }
  :global([data-phone]) .pane {
    padding-top: var(--sp-2);
  }
  :global([data-phone]) .note {
    padding: var(--sp-2) var(--sp-4);
  }
</style>
