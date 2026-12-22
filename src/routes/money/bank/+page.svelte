<script lang="ts">
	/**
	 * Money › Bank: whether each bank feed is syncing, and the imported transactions the budget
	 * wants reviewed. Matching uses the budget's own candidates; approving happens in the account's
	 * register. Bank connections are managed in the budget itself.
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { invalidateAll } from '$app/navigation';
	import { Building2, ExternalLink } from '@lucide/svelte';
	import MoneyGate from '#lib/money/MoneyGate.svelte';
	import { ago, dayLabel } from '#lib/money/labels.js';
	import { money as format } from '#lib/money.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const view = $derived(data.view);
	const currency = $derived(view.summary.currency);
	const money = (value: number) => format(value, { currency, signed: value > 0 });
	const feeds = $derived(view.data?.feeds.feeds ?? []);
	const items = $derived(view.data?.items.items ?? []);
	const accounts = $derived(view.data?.accounts.accounts ?? []);
	const manageUrl = $derived(view.data?.feeds.manageUrl ?? null);
	const accountName = (id: string | null) => accounts.find((a) => a.id === id)?.name ?? null;
	const canWrite = $derived(view.summary.canWrite);
	const failedForm = $derived(form && 'form' in form && 'message' in form ? String(form.form) : null);
	const failure = $derived(form && 'message' in form ? String(form.message) : null);
	const when = (ms: number | null) => (ms ? ago(new Date(ms).toISOString()) : null);
	const day = (ms: number | null) => (ms ? dayLabel(new Date(ms).toISOString()) : 'No date');
	const safeUrl = (url: string | null) => (url && /^https?:\/\//.test(url) ? url : null);

	let saving = $state(false);
	const write: SubmitFunction = () => {
		saving = true;
		return async ({ result, update }) => {
			try {
				if (result.type === 'success' && result.data && 'ok' in result.data) {
					await invalidateAll();
					showToast(String(result.data.message));
				} else await update({ reset: false });
			} finally {
				saving = false;
			}
		};
	};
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
			<ul class="pc-card is-flush pc-list">
				{#each items as item (item.itemId)}
					<li class="pc-row item">
						<span class="pc-row__body">
							<span class="pc-row__title">{item.description}</span>
							<span class="pc-row__meta">{day(item.postedAtMillis)} · {item.state}{item.transactionId ? ' · matched' : ''}{accountName(item.budgetAccountId) ? ` · ${accountName(item.budgetAccountId)}` : ''}</span>
						</span>
						<span class="pc-row__trail pc-num amt">{money(item.amountMilliunits)}</span>
						{#if canWrite}
							<div class="acts">
								{#if item.transactionId}
									<form method="POST" action="?/unmatch" use:enhance={write}>
										<input type="hidden" name="requestId" value={data.requestIds.unmatch} />
										<input type="hidden" name="itemId" value={item.itemId} />
										{#if view.revision !== null}<input type="hidden" name="revision" value={view.revision} />{/if}
										<button class="pc-btn pc-btn--sm" disabled={saving}>Unmatch</button>
									</form>
									{#if item.reviewRequired && item.budgetAccountId}
										<a class="pc-btn pc-btn--sm" href={`/money/account/${encodeURIComponent(item.budgetAccountId)}?approval=needs-approval`}>Approve in register</a>
									{/if}
								{:else if item.matchCandidates.length}
									<p class="pc-row__meta">Match with:</p>
									{#each item.matchCandidates as c (c.transactionId)}
										<form method="POST" action="?/match" use:enhance={write}>
											<input type="hidden" name="requestId" value={data.requestIds.match} />
											<input type="hidden" name="itemId" value={item.itemId} />
											<input type="hidden" name="transactionId" value={c.transactionId} />
											{#if view.revision !== null}<input type="hidden" name="revision" value={view.revision} />{/if}
											<button class="pc-btn pc-btn--sm" disabled={saving}>{c.payee} · {dayLabel(c.date)} · {money(c.amountMilliunits)}</button>
										</form>
									{/each}
								{:else}
									<p class="pc-row__meta">No matching transaction in your budget.</p>
								{/if}
							</div>
						{/if}
						{#if failedForm === `item:${item.itemId}`}<p class="error acts" role="alert">{failure}</p>{/if}
					</li>
				{:else}
					<li class="pc-row"><span class="pc-row__meta">{data.attention === 'all' ? 'No imported items.' : 'Nothing to review.'}</span></li>
				{/each}
			</ul>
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
	.item {
		flex-wrap: wrap;
	}
	.amt {
		font-weight: 700;
		color: var(--ink);
	}
	.acts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		flex-basis: 100%;
	}
	.acts .pc-btn {
		white-space: normal;
		text-align: start;
	}
	.error {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
</style>
