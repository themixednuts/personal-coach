<script lang="ts">
	/**
	 * An account's register (v2 Transactions list), live from the budget: newest first with the
	 * running balance. Add a transaction (one category, a split, or a transfer), edit one (its full
	 * state), approve imported ones, and reconcile against a statement (preview first).
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { ArrowLeftRight, Check, ChevronLeft, ChevronRight, Plus, Scale, Search } from '@lucide/svelte';
	import MoneyGate from '#lib/money/MoneyGate.svelte';
	import SyncStrip from '#lib/money/SyncStrip.svelte';
	import { dayLabel } from '#lib/dates.js';
	import { registerCategories } from '#lib/money/categories.js';
	import { ago } from '#lib/money/labels.js';
	import { keyFor, submitChange } from '#lib/money/submit.js';
	import { amountInput, money as format } from '#lib/money.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet, sheetAbout } from '#lib/ui/sheet.svelte.js';
	import { unfolded } from '#lib/ui/unfolded.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const view = $derived(data.view);
	const register = $derived(view.data?.register ?? null);
	const currency = $derived(view.summary.currency);
	const money = (value: number, signed = false) => format(value, { currency, signed });
	const canWrite = $derived(view.summary.canWrite);
	const rows = $derived(register?.transactions ?? []);
	const otherAccounts = $derived((register?.accounts ?? []).filter((a) => a.id !== register?.selectedAccountId && a.status !== 'closed'));
	const categoryGroups = $derived(registerCategories(register?.categories ?? []));
	/** An entry may keep a category that can't be chosen any more, so it stays in its own list. */
	const kept = (value: string) => {
		const id = value.replace(/^category:/, '');
		if (id === value || categoryGroups.some((g) => g.categories.some((c) => c.id === id))) return null;
		return { value, name: register?.categories.find((c) => c.id === id)?.name ?? 'Its category now' };
	};
	/** The budget doesn't move an entry to another month. */
	const monthOf = (day: string) => {
		const [year, month] = day.split('-').map(Number);
		return { min: `${day.slice(0, 7)}-01`, max: new Date(Date.UTC(year, month, 0)).toISOString().slice(0, 10) };
	};
	const payees = $derived(view.data?.payees.payees ?? []);

	const failedForm = $derived(form && 'form' in form && 'message' in form ? String(form.form) : null);
	const failure = $derived(form && 'message' in form ? String(form.message) : null);
	const reconcile = $derived(form && 'reconcile' in form ? form.reconcile : null);
	const statementBalance = $derived(form && 'statementBalance' in form ? Number(form.statementBalance) : null);

	let saving = $state(false);
	// What was asked for, until another search is typed.
	const asked = $derived(data.filters.search);
	let search = $derived(asked);
	const editId = $derived(sheetAbout('tx-sheet') ?? data.txId ?? (failedForm?.startsWith('edit:') ? failedForm.slice(5) : null));
	const editing = $derived(rows.find((r) => r.id === editId) ?? null);

	const busy = (sending: boolean) => (saving = sending);
	const write = submitChange(busy, closeSheet);
	const keep: SubmitFunction = () => {
		saving = true;
		return async ({ update }) => {
			await update({ reset: false, refreshAll: false });
			saving = false;
		};
	};
	const initial = (text: string) => (text.trim()[0] ?? '·').toUpperCase();
	const where = (row: (typeof rows)[number]) =>
		row.transferAccountId
			? `Transfer ${row.amountMilliunits < 0 ? 'to' : 'from'} ${row.transferAccountName ?? 'another account'}`
			: row.categoryKind === 'split'
				? `Split · ${row.splitLines.map((l) => l.categoryName ?? (l.categoryKind === 'ready-to-assign' ? 'Ready to assign' : 'Transfer')).join(', ')}`
				: row.categoryKind === 'ready-to-assign'
					? 'Ready to assign'
					: (row.categoryName ?? 'No category');
	const valueOf = (kind: string, id: string | null) => (kind === 'ready-to-assign' ? 'rta' : id ? `category:${id}` : '');
	const pageHref = (page: number) => {
		const q = new URLSearchParams();
		if (data.filters.search) q.set('q', data.filters.search);
		if (data.filters.approval !== 'all') q.set('approval', data.filters.approval);
		if (page > 1) q.set('page', String(page));
		return `?${q}`;
	};
	const splitRows = (row: (typeof rows)[number] | null) => {
		const lines = row?.splitLines.filter((l) => l.categoryKind !== 'transfer') ?? [];
		return Array.from({ length: Math.max(4, lines.length + 1) }, (_, i) => lines[i] ?? null).slice(0, 8);
	};
</script>

<svelte:head><title>{data.account?.name ?? 'Account'} · Money</title></svelte:head>

{#snippet categorySelect(name: string, value: string, required = true)}
	{@const old = kept(value)}
	<select {name} {required} aria-label="Category">
		<option value="" disabled selected={!value}>Choose…</option>
		<option value="rta" selected={value === 'rta'}>Ready to assign (income)</option>
		{#if old}<option value={old.value} selected>{old.name}</option>{/if}
		{#each categoryGroups as group (group.name)}
			<optgroup label={group.name}>
				{#each group.categories as c (c.id)}<option value={`category:${c.id}`} selected={value === `category:${c.id}`}>{c.name}</option>{/each}
			</optgroup>
		{/each}
	</select>
{/snippet}

{#snippet problem(name: string)}
	{#if failedForm === name && failure}<p class="pc-error" role="alert">{failure}</p>{/if}
{/snippet}

{#snippet transactionFields(row: (typeof rows)[number] | null, adding: boolean)}
	{@const outflow = row ? row.amountMilliunits < 0 : true}
	{@const split = row?.categoryKind === 'split'}
	{#if adding}
		<div class="pc-seg wide" role="radiogroup" aria-label="Kind">
			<label><input type="radio" name="mode" value="single" checked /> One category</label>
			<label><input type="radio" name="mode" value="split" /> Split</label>
			<label><input type="radio" name="mode" value="transfer" /> Transfer</label>
		</div>
	{:else}
		<input type="hidden" name="mode" value={split ? 'split' : 'single'} />
	{/if}
	<div class="pc-seg wide" role="radiogroup" aria-label="Direction">
		<label><input type="radio" name="direction" value="outflow" defaultChecked={outflow} /> Outflow</label>
		<label><input type="radio" name="direction" value="inflow" defaultChecked={!outflow} /> Inflow</label>
	</div>
	<label class="pc-field">
		<span>Amount</span>
		<span class="pc-field__affix" aria-hidden="true">$</span>
		<input class="pc-num" name="amount" inputmode="decimal" required placeholder="0.00" autocomplete="off" defaultValue={row ? amountInput(Math.abs(row.amountMilliunits)) : ''} />
	</label>
	<label class="pc-field not-transfer">
		<span>Payee</span>
		<input name="payee" maxlength="100" placeholder="Market" autocomplete="off" list="payees" defaultValue={row?.payee ?? ''} />
	</label>
	{#if adding}
		<label class="pc-field only-transfer">
			<span>Other account</span>
			<select name="transferAccountId">
				{#each otherAccounts as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
			</select>
		</label>
	{/if}
	{#if adding || !split}
		<label class="pc-field only-single">
			<span>Category</span>
			{@render categorySelect('category', row ? valueOf(row.categoryKind, row.categoryId) : '', false)}
		</label>
	{/if}
	{#if adding || split}
		<fieldset class="split only-split">
			<legend class="pc-caption">Split lines (same direction; they add up to the amount)</legend>
			{#each splitRows(adding ? null : row) as line, i (i)}
				<div class="line">
					{@render categorySelect(`line${i}Category`, line ? valueOf(line.categoryKind, line.categoryId) : '', false)}
					<input class="pc-num" name={`line${i}Amount`} inputmode="decimal" placeholder="0.00" autocomplete="off" aria-label={`Line ${i + 1} amount`} defaultValue={line ? amountInput(Math.abs(line.amountMilliunits)) : ''} />
					<input class="line-memo" name={`line${i}Memo`} maxlength="500" placeholder="Memo" autocomplete="off" aria-label={`Line ${i + 1} memo`} defaultValue={line?.memo ?? ''} />
				</div>
			{/each}
		</fieldset>
	{/if}
	<label class="pc-field">
		<span>Date</span>
		<input name="date" type="date" required defaultValue={row?.date ?? data.today} {...row ? monthOf(row.date) : {}} />
	</label>
	<label class="pc-field">
		<span>Memo</span>
		<input name="memo" maxlength="500" autocomplete="off" defaultValue={row?.memo ?? ''} />
	</label>
	<label class="check not-transfer"><input type="checkbox" name="cleared" value="cleared" defaultChecked={row ? row.clearedStatus === 'cleared' : false} /> Cleared</label>
{/snippet}

<div class="page register">
	<PageHeader title={data.account?.name ?? 'Account'} back={{ href: '/money/accounts', label: 'Accounts' }} />

	{#if view.gate}
		<MoneyGate gate={view.gate} glance={false} />
	{:else if view.refused}
		<p class="pc-callout" role="alert">{view.refused.message}</p>
	{:else if register && data.account}
		<section class="pc-card balance-card" aria-label="Balance">
			<p class="pc-stat__label">Working balance</p>
			<p class="pc-stat-xl pc-num" class:negative={data.account.balanceMilliunits < 0}>{money(data.account.balanceMilliunits)}</p>
			<p class="pc-row__meta">{money(register.clearedBalanceMilliunits)} cleared · {money(register.unclearedBalanceMilliunits)} uncleared{view.fetchedAt ? ` · as of ${ago(view.fetchedAt)}` : ''}</p>
			{#if canWrite}
				<div class="pc-actions">
					<a class="pc-btn pc-btn--primary" href="#add-tx"><Plus size={16} aria-hidden="true" />Add</a>
					<a class="pc-btn" href="#reconcile"><Scale size={16} aria-hidden="true" />Reconcile</a>
				</div>
			{/if}
		</section>

		<SyncStrip counts={view.summary.outbox} />

		<form class="filters" method="GET">
			<label class="pc-search search">
				<Search size={18} aria-hidden="true" />
				<span class="pc-sr">Search</span>
				<input name="q" type="search" placeholder="Search payee or memo" bind:value={search} />
			</label>
			<label class="check"><input type="checkbox" name="approval" value="needs-approval" defaultChecked={data.filters.approval === 'needs-approval'} /> To approve{register.needsApprovalCount ? ` (${register.needsApprovalCount})` : ''}</label>
			<button class="pc-btn pc-btn--sm">Show</button>
		</form>

		<section aria-labelledby="tx-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="tx-h">Transactions</h2><span class="pc-sh__meta">{register.matchingTransactionCount}</span></div>
			<ul class="pc-card is-flush pc-list" aria-label={`${data.account.name} register`}>
				{#each rows as row (row.id)}
					<li class="pc-row tx" data-cleared={row.clearedStatus}>
						<span class="pc-circle avatar" aria-hidden="true">{#if row.transferAccountId}<ArrowLeftRight size={14} />{:else}{initial(row.payee)}{/if}</span>
						<a class="pc-row__body" href={`?tx=${encodeURIComponent(row.id)}#tx-sheet`} data-about={row.id}>
							<span class="pc-row__title">{row.payee || where(row)}</span>
							<span class="pc-row__sub">{where(row)} · {dayLabel(row.date)}{row.clearedStatus === 'reconciled' ? ' · reconciled' : row.clearedStatus === 'cleared' ? ' · cleared' : ''}{row.memo ? ` · ${row.memo}` : ''}</span>
						</a>
						<span class="amounts">
							<span class="pc-num amt" class:in={row.amountMilliunits > 0}>{money(row.amountMilliunits, true)}</span>
							{#if row.balanceAfterMilliunits !== null}<span class="pc-row__meta pc-num">{money(row.balanceAfterMilliunits)}</span>{/if}
						</span>
						{#if !row.approved && canWrite}
							<form method="POST" action="?/approve" data-form={`approve:${row.id}`} use:enhance={submitChange(busy)}>
								<input type="hidden" name="requestId" value={keyFor(form, `approve:${row.id}`, data.requestIds.approve)} />
								<input type="hidden" name="id" value={row.id} />
								<input type="hidden" name="revision" value={row.revision} />
								<input type="hidden" name="flag" value={row.flag ?? ''} />
								<button class="pc-btn pc-btn--sm" aria-label={`Approve ${row.payee}`} disabled={saving}><Check size={14} aria-hidden="true" />Approve</button>
							</form>
						{/if}
					</li>
					{#if failedForm === `approve:${row.id}`}<li class="pc-row">{@render problem(`approve:${row.id}`)}</li>{/if}
				{:else}
					<li class="pc-row"><span class="pc-row__meta">{data.filters.search || data.filters.approval !== 'all' ? 'Nothing matches.' : 'No transactions yet.'}</span></li>
				{/each}
			</ul>
			{#if register.hasPreviousPage || register.hasNextPage}
				<nav class="pages" aria-label="Pages">
					{#if register.hasPreviousPage}<a class="pc-btn pc-btn--sm" href={pageHref(data.filters.page - 1)}><ChevronLeft size={14} aria-hidden="true" />Newer</a>{/if}
					{#if register.hasNextPage}<a class="pc-btn pc-btn--sm" href={pageHref(data.filters.page + 1)}>Older<ChevronRight size={14} aria-hidden="true" /></a>{/if}
				</nav>
			{/if}
		</section>

		{#if canWrite}
			{@const closed = data.account.status === 'closed'}
			<section class="pc-actions pc-asks status">
				<details {...unfolded(failedForm === 'status')}>
					<summary class="pc-btn pc-btn--sm pc-btn--plain">{closed ? 'Reopen account…' : 'Close account…'}</summary>
					{#if !closed && data.account.balanceMilliunits !== 0}
						<p class="pc-row__meta">It still has {money(data.account.balanceMilliunits)}. Move that to another account, or reconcile it to zero, and then close it.</p>
					{:else}
						<form method="POST" action="?/status" data-form="status" use:enhance={write}>
							<input type="hidden" name="requestId" value={keyFor(form, 'status', data.requestIds.status)} />
							{#if view.revision !== null}<input type="hidden" name="revision" value={view.revision} />{/if}
							<input type="hidden" name="name" value={data.account.name} />
							<input type="hidden" name="status" value={closed ? 'active' : 'closed'} />
							<p class="pc-row__meta">{closed ? 'It can be used again.' : 'Its transactions stay. You can reopen it here.'}</p>
							{@render problem('status')}
							<button class="pc-btn pc-btn--sm pc-btn--primary" disabled={saving}>{closed ? 'Reopen it' : 'Close it'}</button>
						</form>
					{/if}
				</details>
			</section>
		{/if}
	{/if}
</div>

<datalist id="payees">{#each payees as p (p.payeeId)}<option value={p.name}></option>{/each}</datalist>

{#if register && canWrite}
	<Sheet id="add-tx" title="Add transaction" initiallyOpen={failedForm === 'add'}>
		<form class="sheet-form tx-form" method="POST" action="?/add" data-form="add" data-clear use:enhance={write}>
			<input type="hidden" name="requestId" value={keyFor(form, 'add', data.requestIds.add)} />
			{@render transactionFields(null, true)}
			{@render problem('add')}
			<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>{saving ? 'Adding…' : 'Add'}</button>
		</form>
	</Sheet>

	<Sheet id="tx-sheet" title={editing ? editing.payee || 'Transaction' : 'Transaction'} initiallyOpen={!!editing && (!!data.txId || !!failedForm?.startsWith('edit:'))}>
		{#if editing}{#key editing.id}
			{#if editing.clearedStatus === 'reconciled' || editing.transferPeerClearedStatus === 'reconciled'}
				<p class="pc-callout">Reconciled transactions are locked.</p>
			{:else if editing.transferId && editing.transferPeerClearedStatus}
				{@const [from, to] = editing.amountMilliunits < 0 ? [editing.clearedStatus, editing.transferPeerClearedStatus] : [editing.transferPeerClearedStatus, editing.clearedStatus]}
				<form class="sheet-form" method="POST" action="?/editTransfer" data-form={`edit:${editing.id}`} use:enhance={write}>
					<input type="hidden" name="requestId" value={keyFor(form, `edit:${editing.id}`, data.requestIds.transfer)} />
					<input type="hidden" name="id" value={editing.id} />
					<input type="hidden" name="transferId" value={editing.transferId} />
					<input type="hidden" name="revision" value={editing.revision} />
					<input type="hidden" name="fromCleared" value={from} />
					<input type="hidden" name="toCleared" value={to} />
					<p class="pc-body">{where(editing)}</p>
					<label class="pc-field">
						<span>Amount</span>
						<span class="pc-field__affix" aria-hidden="true">$</span>
						<input class="pc-num" name="amount" inputmode="decimal" required defaultValue={amountInput(Math.abs(editing.amountMilliunits))} />
					</label>
					<label class="pc-field"><span>Date</span><input name="date" type="date" required defaultValue={editing.date} {...monthOf(editing.date)} /></label>
					<label class="pc-field"><span>Memo</span><input name="memo" maxlength="500" defaultValue={editing.memo ?? ''} /></label>
					{@render problem(`edit:${editing.id}`)}
					<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>Save transfer</button>
				</form>
				<details class="danger">
					<summary class="pc-btn pc-btn--plain">Remove transfer…</summary>
					<form method="POST" action="?/removeTransfer" data-form={`edit:${editing.id}`} use:enhance={write}>
						<input type="hidden" name="requestId" value={keyFor(form, `edit:${editing.id}`, data.requestIds.remove)} />
						<input type="hidden" name="id" value={editing.id} />
						<input type="hidden" name="transferId" value={editing.transferId} />
						<input type="hidden" name="revision" value={editing.revision} />
						<button class="pc-btn pc-btn--accent" disabled={saving}>Remove both sides</button>
					</form>
				</details>
			{:else if editing.transferId || editing.splitLines.some((l) => l.categoryKind === 'transfer')}
				<p class="pc-callout">This includes a transfer; edit it in your budget.</p>
			{:else if !['category', 'ready-to-assign', 'split'].includes(editing.categoryKind)}
				<p class="pc-callout">This has no category to choose here; edit it in your budget.</p>
			{:else}
				<form class="sheet-form tx-form" method="POST" action="?/edit" data-form={`edit:${editing.id}`} use:enhance={write}>
					<input type="hidden" name="requestId" value={keyFor(form, `edit:${editing.id}`, data.requestIds.edit)} />
					<input type="hidden" name="id" value={editing.id} />
					<input type="hidden" name="revision" value={editing.revision} />
					{@render transactionFields(editing, false)}
					{@render problem(`edit:${editing.id}`)}
					<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>Save</button>
				</form>
			{/if}
		{/key}{/if}
	</Sheet>

	<Sheet id="reconcile" title="Reconcile" initiallyOpen={failedForm === 'reconcile' || !!reconcile}>
		<form class="sheet-form" method="POST" action="?/reconcilePreview" use:enhance={keep}>
			<p class="pc-row__meta">Enter your statement's balance. Nothing changes until you confirm.</p>
			<label class="pc-field">
				<span>Statement balance</span>
				<span class="pc-field__affix" aria-hidden="true">$</span>
				<input class="pc-num" name="statementBalance" inputmode="decimal" required autocomplete="off" defaultValue={statementBalance !== null ? amountInput(statementBalance) : ''} />
			</label>
			<label class="pc-field"><span>Statement date</span><input name="asOfDate" type="date" required defaultValue={reconcile?.asOfDate ?? data.today} /></label>
			<button class="pc-btn pc-btn--lg" class:pc-btn--primary={!reconcile} disabled={saving}>Check</button>
		</form>
		{#if reconcile && statementBalance !== null}
			<dl class="facts pc-card is-flush">
				<div><dt>Cleared in your budget</dt><dd class="pc-num">{money(reconcile.computedClearedBalanceMilliunits)}</dd></div>
				<div><dt>Statement</dt><dd class="pc-num">{money(reconcile.externalBalanceMilliunits)}</dd></div>
				<div><dt>Difference</dt><dd class="pc-num" class:negative={reconcile.differenceMilliunits !== 0}>{money(reconcile.differenceMilliunits, true)}</dd></div>
				<div><dt>Transactions to lock</dt><dd>{reconcile.eligibleTransactionCount}</dd></div>
			</dl>
			<form class="sheet-form" method="POST" action="?/reconcile" data-form="reconcile" use:enhance={write}>
				<input type="hidden" name="requestId" value={keyFor(form, 'reconcile', data.requestIds.reconcile)} />
				<input type="hidden" name="revision" value={reconcile.revision} />
				<input type="hidden" name="asOfDate" value={reconcile.asOfDate} />
				<input type="hidden" name="statementBalanceMilliunits" value={statementBalance} />
				{#if reconcile.differenceMilliunits !== 0}
					<label class="check"><input type="checkbox" name="createAdjustment" required /> Add an adjustment of {money(reconcile.differenceMilliunits, true)}</label>
				{/if}
				<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>Reconcile</button>
			</form>
		{/if}
		{@render problem('reconcile')}
	</Sheet>
{/if}

<style>
	.balance-card {
		display: grid;
		gap: var(--space-1);
	}
	.balance-card .negative,
	.negative {
		color: var(--danger);
	}
	.balance-card .pc-actions {
		margin-top: var(--space-2);
	}
	.filters {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-4);
	}
	.check {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--tap);
	}
	.filters .search {
		flex: 1 1 12rem;
	}
	.tx {
		align-items: center;
	}
	.tx .pc-row__body {
		color: inherit;
		text-decoration: none;
		min-width: 0;
	}
	.tx .pc-row__sub {
		overflow-wrap: anywhere;
	}
	.amounts {
		display: grid;
		justify-items: end;
		flex: none;
	}
	.amt {
		font-weight: 700;
	}
	.amt.in {
		color: var(--done);
	}
	.tx[data-cleared='uncleared'] .amt {
		opacity: 0.8;
	}
	.pages {
		display: flex;
		justify-content: space-between;
		margin-top: var(--space-3);
	}
	.sheet-form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.sheet-form + .sheet-form,
	.facts {
		margin-top: var(--space-3);
	}
	.pc-seg.wide {
		display: flex;
	}
	.pc-seg.wide > label {
		flex: 1;
	}
	.split {
		display: grid;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		border: 0;
	}
	.line {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 7rem;
		gap: var(--space-2);
	}
	.line-memo {
		grid-column: 1 / -1;
	}
	.line select,
	.line input {
		min-height: var(--tap);
		min-width: 0;
	}
	/* Only the fields the chosen kind uses; CSS reads the choice, so it works without JavaScript. */
	.tx-form .only-split,
	.tx-form .only-transfer {
		display: none;
	}
	.tx-form:has(input[name='mode'][value='split']:checked) .only-split,
	.tx-form:has(input[name='mode'][value='split'][type='hidden']) .only-split,
	.tx-form:has(input[name='mode'][value='transfer']:checked) .only-transfer {
		display: grid;
	}
	.tx-form:has(input[name='mode'][value='split']:checked) .only-single,
	.tx-form:has(input[name='mode'][value='transfer']:checked) .only-single,
	.tx-form:has(input[name='mode'][value='transfer']:checked) .not-transfer {
		display: none;
	}
	.facts div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
	}
	.facts dt {
		color: var(--ink-2);
	}
	.facts dd {
		margin: 0;
		font-weight: 700;
	}
	.danger,
	.status {
		margin-top: var(--space-4);
	}
	.danger > summary {
		list-style: none;
		width: fit-content;
	}
</style>
