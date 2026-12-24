<script lang="ts">
	/**
	 * Money › Accounts: open accounts by kind with working balances (cleared and uncleared under
	 * them), approvals waiting, and each bank feed's health. Net worth is the sum the budget
	 * reports per account, never a guess. Closed accounts fold away.
	 */
	import { enhance } from '$app/forms';
	import { ChevronRight, CreditCard, Landmark, LineChart, Plus } from '@lucide/svelte';
	import MoneyGate from '#lib/money/MoneyGate.svelte';
	import SyncStrip from '#lib/money/SyncStrip.svelte';
	import { dayLabel } from '#lib/dates.js';
	import { accountKindText, ago } from '#lib/money/labels.js';
	import { keyFor, submitChange } from '#lib/money/submit.js';
	import { money as format } from '#lib/money.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet } from '#lib/ui/sheet.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const view = $derived(data.view);
	const currency = $derived(view.summary.currency);
	const money = (value: number) => format(value, { currency });
	const all = $derived(view.data?.accounts.accounts ?? []);
	const open = $derived(all.filter((a) => a.status !== 'closed'));
	const closed = $derived(all.filter((a) => a.status === 'closed'));
	const netWorth = $derived(open.reduce((sum, a) => sum + a.workingBalanceMilliunits, 0));
	const icons: Record<string, typeof Landmark> = { cash: Landmark, credit: CreditCard, tracking: LineChart };
	const headings: Record<string, string> = { cash: 'Cash', credit: 'Credit cards', tracking: 'Tracking' };
	/** A kind this app doesn't know is still an account with a balance. */
	const byKind = $derived(
		[...Object.keys(headings), null].map((kind) => ({
			heading: kind ? headings[kind] : 'Other',
			list: open.filter((a) => (kind ? a.kind === kind : !(a.kind in headings)))
		}))
	);
	const transactions = $derived(view.data?.transactions ?? null);
	const failure = $derived(form && 'form' in form && form.form === 'account' && 'message' in form ? String(form.message) : null);

	let saving = $state(false);
	const write = submitChange((sending) => (saving = sending), closeSheet);
	const feedText = (feed: NonNullable<(typeof all)[number]['bankFeed']>) =>
		feed.lifecycle === 'active'
			? `Bank feed · ${feed.lastSuccessfulAtMillis ? `synced ${ago(new Date(feed.lastSuccessfulAtMillis).toISOString())}` : 'not synced yet'}`
			: `Bank feed ${feed.lifecycle}`;
</script>

<svelte:head><title>{data.category ? `${data.category.name ?? 'Category'} · Money` : 'Accounts · Money'}</title></svelte:head>

{#snippet accountRow(account: (typeof all)[number])}
	{@const Icon = icons[account.kind] ?? Landmark}
	<li>
		<a class="pc-row" href={`/money/account/${encodeURIComponent(account.id)}`}>
			<span class="pc-thumb is-sm"><Icon size={20} aria-hidden="true" /></span>
			<span class="pc-row__body">
				<span class="pc-row__title">{account.name}</span>
				<span class="pc-row__meta"
					>{accountKindText[account.kind] ?? 'Account'}{account.unclearedBalanceMilliunits ? ` · ${money(account.clearedBalanceMilliunits)} cleared` : ''}{account.needsApprovalCount ? ` · ${account.needsApprovalCount} to approve` : ''}{account.bankFeed ? ` · ${feedText(account.bankFeed)}` : ''}</span
				>
			</span>
			<span class="pc-row__trail balance pc-num" class:negative={account.workingBalanceMilliunits < 0}>{money(account.workingBalanceMilliunits)}</span>
			<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
		</a>
	</li>
{/snippet}

<div class="page accounts">
	{#if data.category}<PageHeader title={data.category.name ?? 'Category'} back={{ href: '/money', label: 'Plan' }} />{/if}
	{#if view.gate}
		<MoneyGate gate={view.gate} glance={false} />
	{:else if view.refused}
		<p class="pc-callout" role="alert">{view.refused.message}</p>
	{:else if data.category && transactions}
		<section aria-labelledby="tx-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="tx-h">Transactions</h2><span class="pc-sh__meta">{transactions.matchingTransactionCount}</span></div>
			<ul class="pc-card is-flush pc-list">
				{#each transactions.transactions as tx (tx.id)}
					<li>
						<a class="pc-row" href={`/money/account/${encodeURIComponent(tx.accountId)}?tx=${encodeURIComponent(tx.id)}#tx-sheet`}>
							<span class="pc-row__body">
								<span class="pc-row__title">{tx.payee || 'No payee'}</span>
								<span class="pc-row__meta">{dayLabel(tx.date)} · {tx.accountName}{tx.splitLines.length ? ` · split, ${money(tx.amountMilliunits)} in all` : ''}</span>
							</span>
							<span class="pc-row__trail pc-num">{money(tx.categoryAmountMilliunits ?? tx.amountMilliunits)}</span>
						</a>
					</li>
				{:else}
					<li class="pc-row"><span class="pc-row__meta">No transactions in this category.</span></li>
				{/each}
			</ul>
			{#if transactions.hasNextPage}<p class="pc-row__meta">Showing the newest 50.</p>{/if}
		</section>
	{:else if view.data}
		<section class="pc-card net" aria-labelledby="net-h">
			<h2 class="pc-stat__label" id="net-h">Net worth</h2>
			<p class="pc-stat-xl pc-num" class:negative={netWorth < 0}>{money(netWorth)}</p>
			<p class="pc-row__meta">Working balances of {open.length} open {open.length === 1 ? 'account' : 'accounts'}{view.fetchedAt ? ` · as of ${ago(view.fetchedAt)}` : ''}</p>
		</section>
		<SyncStrip counts={view.summary.outbox} />

		<div class="groups">
		{#each byKind as { heading, list } (heading)}
			{#if list.length}
				<section aria-label={heading}>
					<div class="pc-sh"><h2 class="pc-sh__title">{heading}</h2><span class="pc-sh__meta pc-num">{money(list.reduce((s, a) => s + a.workingBalanceMilliunits, 0))}</span></div>
					<ul class="pc-card is-flush pc-list">{#each list as account (account.id)}{@render accountRow(account)}{/each}</ul>
				</section>
			{/if}
		{/each}
		</div>
		{#if !open.length}<p class="pc-section-note">No open accounts yet.</p>{/if}

		{#if view.summary.canWrite}
			<div class="pc-actions add">
				<a class="pc-btn" href="#add-account"><Plus size={16} aria-hidden="true" />Add account</a>
			</div>
		{/if}

		{#if closed.length}
			<details class="closed">
				<summary class="pc-sh__title">Closed accounts ({closed.length})</summary>
				<ul class="pc-card is-flush pc-list">{#each closed as account (account.id)}{@render accountRow(account)}{/each}</ul>
			</details>
		{/if}
	{/if}
</div>

{#if view.data && view.summary.canWrite}
	<Sheet id="add-account" title="Add account" initiallyOpen={!!failure}>
		<form class="sheet-form" method="POST" action="?/addAccount" data-form="account" data-clear use:enhance={write}>
			<input type="hidden" name="requestId" value={keyFor(form, 'account', data.requestIds.account)} />
			{#if view.revision !== null}<input type="hidden" name="revision" value={view.revision} />{/if}
			<label class="pc-field">
				<span>Name</span>
				<input name="name" required maxlength="80" placeholder="Checking" autocomplete="off" />
			</label>
			<div class="pc-seg wide" role="radiogroup" aria-label="Account type">
				<label><input type="radio" name="kind" value="cash" checked /> Cash</label>
				<label><input type="radio" name="kind" value="credit" /> Credit</label>
				<label><input type="radio" name="kind" value="tracking" /> Tracking</label>
			</div>
			<label class="pc-field">
				<span>Balance</span>
				<span class="pc-field__affix" aria-hidden="true">$</span>
				<input class="pc-num" name="openingBalance" inputmode="decimal" placeholder="0.00" autocomplete="off" />
			</label>
			<label class="pc-field">
				<span>As of</span>
				<input name="date" type="date" defaultValue={data.today} required />
			</label>
			<p class="pc-section-note credit-hint">Use a minus for card debt (e.g. −420.00).</p>
			{#if failure}<p class="pc-error" role="alert">{failure}</p>{/if}
			<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>{saving ? 'Adding…' : 'Add account'}</button>
		</form>
	</Sheet>
{/if}

<style>
	.accounts > section {
		margin-top: var(--space-4);
	}
	.accounts > section:first-child {
		margin-top: 0;
	}
	/* Desktop: the kinds of account side by side, so a name isn't a page away from its balance. */
	@media (min-width: 70rem) {
		.groups:has(> section + section) {
			display: grid;
			grid-template-columns: repeat(2, minmax(0, 1fr));
			align-items: start;
			column-gap: var(--space-6);
		}
	}
	.net .negative,
	.balance.negative {
		color: var(--danger);
	}
	.balance {
		color: var(--ink);
		font-size: 16px;
		font-weight: 700;
	}
	.add {
		margin-top: var(--space-3);
	}
	.closed {
		margin-top: var(--space-5);
	}
	.closed > summary {
		min-height: var(--tap);
		display: flex;
		align-items: center;
		cursor: pointer;
	}
	.sheet-form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.pc-seg.wide {
		display: flex;
	}
	.pc-seg.wide > label {
		flex: 1;
	}
	.credit-hint {
		display: none;
	}
	.sheet-form:has(input[name='kind'][value='credit']:checked) .credit-hint {
		display: block;
	}
</style>
