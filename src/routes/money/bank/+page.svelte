<script lang="ts">
	/**
	 * Money › Bank: whether each bank feed is syncing, and the imported transactions the budget
	 * wants an answer about: what it is, or which amount is right. Matching uses the budget's own
	 * candidates. Bank connections are managed in the budget itself.
	 */
	import { enhance } from '$app/forms';
	import { Building2, ExternalLink } from '@lucide/svelte';
	import MoneyGate from '#lib/money/MoneyGate.svelte';
	import { dayLabel } from '#lib/dates.js';
	import { askOf, bankDay, canLeaveOut, differenceOf, leftOutText, questionOf, whyFixed, type Ask } from '#lib/money/bank.js';
	import { ago } from '#lib/money/labels.js';
	import { keyFor, submitChange } from '#lib/money/submit.js';
	import { money as format } from '#lib/money.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	type Item = NonNullable<typeof data.view.data>['items']['items'][number];
	const view = $derived(data.view);
	const currency = $derived(view.summary.currency);
	/** Amounts stand in sentences here: the word joiner keeps a sign with its figure. */
	const money = (value: number) => format(value, { currency, signed: value > 0 }).replace(/^[−+]/, '$&\u2060');
	const feeds = $derived(view.data?.feeds.feeds ?? []);
	const items = $derived(view.data?.items.items ?? []);
	const accounts = $derived(view.data?.accounts.accounts ?? []);
	const manageUrl = $derived(view.data?.feeds.manageUrl ?? null);
	const accountName = (id: string | null) => accounts.find((a) => a.id === id)?.name ?? null;
	const canWrite = $derived(view.summary.canWrite);
	const failedForm = $derived(form && 'form' in form && 'message' in form ? String(form.form) : null);
	const failure = $derived(form && 'message' in form ? String(form.message) : null);
	/** The item it was about isn't in the list any more: answered elsewhere, most likely. */
	const orphan = $derived(failedForm?.startsWith('item:') && !items.some((i) => failedForm === `item:${i.itemId}`));
	const when = (ms: number | null) => (ms ? ago(new Date(ms).toISOString()) : null);
	const safeUrl = (url: string | null) => (url && /^https?:\/\//.test(url) ? url : null);

	let saving = $state(false);
	const write = submitChange((sending) => (saving = sending));
	const feedState = (f: (typeof feeds)[number]) =>
		f.attention.unlinked
			? 'Unlinked: relink it in your budget'
			: f.attention.paused
				? 'Paused'
				: f.attention.lastSyncFailed
					? `Last sync failed${f.lastSuccessfulAtMillis ? ` · last good ${when(f.lastSuccessfulAtMillis)}` : ''}`
					: f.lastSuccessfulAtMillis
						? `Synced ${when(f.lastSuccessfulAtMillis)}`
						: 'Not synced yet';
</script>

<svelte:head><title>Bank · Money</title></svelte:head>

{#snippet fields(item: Item)}
	<input type="hidden" name="requestId" value={keyFor(form, `item:${item.itemId}`, data.requestIds.item)} />
	<input type="hidden" name="itemId" value={item.itemId} />
	{#if view.revision !== null}<input type="hidden" name="revision" value={view.revision} />{/if}
{/snippet}

{#snippet simple(item: Item, action: string, label: string)}
	<form method="POST" action={`?/${action}`} data-form={`item:${item.itemId}`} use:enhance={write}>
		{@render fields(item)}
		<button class="pc-btn pc-btn--sm" disabled={saving} aria-label={`${label}: ${item.description}`}>{label}</button>
	</form>
{/snippet}

{#snippet add(item: Item, label: string, note: string)}
	<details name={`item-${item.itemId}`}>
		<summary class="pc-btn pc-btn--sm" aria-label={`${label}: ${item.description}`}>{label}</summary>
		<form method="POST" action="?/add" data-form={`item:${item.itemId}`} use:enhance={write}>
			{@render fields(item)}
			<p class="pc-row__meta">{note} It can't be taken back from here.</p>
			<button class="pc-btn pc-btn--sm pc-btn--primary" disabled={saving}>Add it</button>
		</form>
	</details>
{/snippet}

{#snippet candidates(item: Item)}
	{#each item.matchCandidates as c (c.transactionId)}
		{@const other = c.amountMilliunits !== item.amountMilliunits}
		<form class="candidate" method="POST" action="?/match" data-form={`item:${item.itemId}`} use:enhance={write}>
			{@render fields(item)}
			<input type="hidden" name="transactionId" value={c.transactionId} />
			{#if other}<input type="hidden" name="done" value="Matched. Now say which amount is right." />{/if}
			<span class="pc-row__body">
				<span class="pc-row__title">{c.payee}</span>
				<span class="pc-row__meta">{dayLabel(c.date)}{c.memo ? ` · ${c.memo}` : ''}{c.clearedStatus === 'reconciled' ? ' · reconciled' : ''}</span>
			</span>
			<span class="pc-num">{money(c.amountMilliunits)}</span>
			<button class="pc-btn pc-btn--sm" disabled={saving} aria-label={`Match with ${c.payee}, ${dayLabel(c.date)}`}>Match</button>
		</form>
	{/each}
{/snippet}

{#snippet question(item: Item, ask: Ask)}
	{@const account = accountName(item.budgetAccountId) ?? 'the account'}
	{#if ask === 'undecided'}
		<p>{questionOf(item, money)}</p>
		{#if canWrite}
			{@render candidates(item)}
			<div class="pc-actions pc-asks">
				{@render add(item, item.matchCandidates.length ? 'No, add it separately' : 'Add to budget', `Adds ${money(item.amountMilliunits)} to ${account}.`)}
				{#if canLeaveOut(item)}{@render simple(item, 'leaveOut', 'Leave it out')}{/if}
			</div>
		{/if}
	{:else if (ask === 'changed' || ask === 'gone') && item.transactionId}
		{@const entry = data.entries[item.itemId] ?? null}
		{@const { title, text } = differenceOf(item, entry, money)}
		{@const otherAmount = item.state === 'posted' && !!entry && entry.amountMilliunits !== item.amountMilliunits}
		<p><strong>{title}.</strong> {text}</p>
		{#if canWrite}
			<div class="pc-actions">
				{#if otherAmount && entry && !whyFixed(entry)}
					<form method="POST" action="?/useAmount" data-form={`item:${item.itemId}`} use:enhance={write}>
						{@render fields(item)}
						<input type="hidden" name="transactionId" value={entry.id} />
						<input type="hidden" name="entryRevision" value={entry.revision} />
						<input type="hidden" name="amountMilliunits" value={item.amountMilliunits} />
						<input type="hidden" name="entry" value={JSON.stringify({ date: entry.date, payee: entry.payee, memo: entry.memo ?? '', categoryKind: entry.categoryKind, categoryId: entry.categoryId, clearedStatus: entry.clearedStatus })} />
						<button class="pc-btn pc-btn--sm pc-btn--primary" disabled={saving}>Use {money(item.amountMilliunits)}</button>
					</form>
				{/if}
				<form method="POST" action="?/match" data-form={`item:${item.itemId}`} use:enhance={write}>
					{@render fields(item)}
					<input type="hidden" name="transactionId" value={item.transactionId} />
					<input type="hidden" name="done" value="Kept as it is." />
					<button class="pc-btn pc-btn--sm" disabled={saving}>{otherAmount && entry ? `Keep ${money(entry.amountMilliunits)}` : 'Keep my entry'}</button>
				</form>
				{@render simple(item, 'unmatch', 'Unmatch')}
				<a class="pc-btn pc-btn--sm pc-btn--plain" href={`/money/account/${encodeURIComponent(item.budgetAccountId)}?tx=${encodeURIComponent(item.transactionId)}#tx-sheet`}>Open entry</a>
			</div>
		{/if}
	{:else if ask === 'leftOut'}
		<p>{leftOutText(item)}</p>
		{#if canWrite}
			<div class="pc-actions pc-asks">
				{@render add(item, 'Add it after all', `Adds ${money(item.amountMilliunits)} to ${account}. If your balance counts it already, it will count twice.`)}
			</div>
		{/if}
	{:else if ask === 'held'}
		{#if item.transactionId}
			<p>Matched with your entry. It isn't cleared until it settles.</p>
			{#if canWrite}<div class="pc-actions">{@render simple(item, 'unmatch', 'Unmatch')}</div>{/if}
		{:else if item.matchCandidates.length}
			<p>Is it one of these?</p>
			{#if canWrite}{@render candidates(item)}{/if}
		{:else}
			<p>Not in your budget until it settles.</p>
		{/if}
	{:else if ask === 'done'}
		{#if item.transactionId}
			<p>In your budget.</p>
			{#if canWrite}<div class="pc-actions">{@render simple(item, 'unmatch', 'Unmatch')}</div>{/if}
		{:else}
			<p>Nothing came of it.</p>
		{/if}
	{:else}
		<p>This app doesn't know this kind of bank activity yet. Look at it in your budget.</p>
	{/if}
{/snippet}

<div class="page bank">
	{#if view.gate}
		<MoneyGate gate={view.gate} glance={false} />
	{:else if view.refused}
		<p class="pc-callout" role="alert">{view.refused.message}</p>
	{:else if view.data}
		<section aria-labelledby="feeds-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="feeds-h">Bank feeds</h2><span class="pc-sh__meta">{feeds.length}</span></div>
			<ul class="pc-card is-flush pc-list">
				{#each feeds as feed (feed.feedId)}
					<li class="pc-row" data-attention={feed.needsAttention || undefined}>
						<span class="pc-thumb is-sm"><Building2 size={18} aria-hidden="true" /></span>
						<span class="pc-row__body">
							<span class="pc-row__title">{feed.accountName}</span>
							<span class="pc-row__meta">{feedState(feed)}{feed.attention.reviewCount ? ` · ${feed.attention.reviewCount} to review` : ''}{accountName(feed.budgetAccountId) ? ` · ${accountName(feed.budgetAccountId)}` : ' · not linked to an account'}</span>
						</span>
						{#if feed.balanceMilliunits !== null}<span class="pc-row__trail pc-num">{format(feed.balanceMilliunits, { currency })}</span>{/if}
					</li>
				{:else}
					<li class="pc-row"><span class="pc-row__meta">No bank feeds. Add one in your budget.</span></li>
				{/each}
			</ul>
			{#if safeUrl(manageUrl)}
				<a class="pc-btn manage" href={safeUrl(manageUrl)} target="_blank" rel="noopener noreferrer">Manage bank connections<ExternalLink size={14} aria-hidden="true" /></a>
			{/if}
		</section>

		<section aria-labelledby="review-h">
			<div class="pc-sh">
				<h2 class="pc-sh__title" id="review-h">{data.attention === 'all' ? 'Imported items' : 'To review'}</h2>
				<a class="pc-sh__link" href={data.attention === 'all' ? '?' : '?show=all'}>{data.attention === 'all' ? 'Only to review' : 'Show all'}</a>
			</div>
			{#if orphan}<p class="pc-error orphan" role="alert">{failure}</p>{/if}
			<ul class="pc-card is-flush pc-list">
				{#each items as item (item.itemId)}
					{@const ask = askOf(item)}
					<li class="pc-row item" data-ask={ask}>
						<span class="pc-row__body">
							<span class="pc-row__title">{item.description}</span>
							<span class="pc-row__meta">{dayLabel(bankDay(item.postedAtMillis, view.summary.timeZone))}{item.state === 'pending' ? ' · not settled yet' : item.state === 'removed' ? ' · withdrawn by the bank' : ''}{accountName(item.budgetAccountId) ? ` · ${accountName(item.budgetAccountId)}` : ''}</span>
						</span>
						<span class="pc-row__trail pc-num amt">{money(item.amountMilliunits)}</span>
						<div class="ask">{@render question(item, ask)}</div>
						{#if failedForm === `item:${item.itemId}`}<p class="pc-error ask" role="alert">{failure}</p>{/if}
					</li>
				{:else}
					<li class="pc-row"><span class="pc-row__meta">{data.attention === 'all' ? 'No imported items.' : 'Nothing to review.'}</span></li>
				{/each}
			</ul>
			{#if items.length >= 200}<p class="pc-row__meta">Showing 200. What needs an answer comes first.</p>{/if}
		</section>
	{/if}
</div>

<style>
	.bank > section + section {
		margin-top: var(--space-4);
	}
	[data-attention] .pc-row__meta {
		color: var(--accent);
	}
	.manage {
		margin-top: var(--space-3);
	}
	.orphan {
		margin-bottom: var(--space-3);
	}
	.item {
		flex-wrap: wrap;
	}
	.amt {
		font-weight: 700;
		color: var(--ink);
	}
	.ask {
		display: grid;
		gap: var(--space-2);
		flex-basis: 100%;
		color: var(--ink-2);
	}
	.candidate {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--hairline);
		border-radius: var(--radius-md);
		color: var(--ink);
	}
</style>
