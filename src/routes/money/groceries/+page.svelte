<script lang="ts">
	/**
	 * Log grocery prices: the grocery transactions from your budget that haven't been itemised.
	 * Open one to add what you bought with package sizes, or skip it. What was itemised and isn't
	 * in the kitchen yet leads to the pantry's Add sheet, which lists the same items to put away.
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { ChevronRight } from '@lucide/svelte';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import MoneyGate from '#lib/money/MoneyGate.svelte';
	import { dayLabel } from '#lib/dates.js';
	import { money as format } from '#lib/money.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const gate = $derived(data.gate ?? (data.groceries.kind === 'unavailable' ? { ...data.groceries, configured: true } : null));
	const live = $derived(data.groceries.kind === 'live' ? data.groceries.data : null);
	const money = (value: number) => format(value, { currency: data.summary.currency });
	const failedForm = $derived(form && 'form' in form && 'message' in form ? String(form.form) : null);
	const failure = $derived(form && 'message' in form ? String(form.message) : null);
	let saving = $state(false);
	const toPutAway = $derived.by(() => {
		const names = (data.bought ?? []).map((b) => b.name);
		return names.length > 4 ? `${names.slice(0, 3).join(', ')} and ${names.length - 3} more` : names.join(', ');
	});

	const skip = (payee: string): SubmitFunction => () => {
		saving = true;
		return async ({ result, update }) => {
			try {
				if (result.type === 'success' && result.data && 'id' in result.data) {
					const id = String(result.data.id);
					await refreshQuietly('all');
					if (!result.data.undone)
						showToast(`Skipped ${payee}.`, {
							label: 'Undo',
							run: async () => {
								const body = new FormData();
								body.set('transactionId', id);
								body.set('undo', '1');
								await fetch('?/skip', { method: 'POST', body, headers: { 'x-sveltekit-action': 'true' } });
								await refreshQuietly('all');
							}
						});
				} else await update({ reset: false });
			} finally {
				saving = false;
			}
		};
	};
</script>

<svelte:head><title>Log grocery prices · Money</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Log grocery prices" back={{ href: '/money', label: 'Money' }} />

	{#if toPutAway}
		<section class="pc-card is-flush put-away" aria-labelledby="put-away-h">
			<div class="pc-row">
				<div class="pc-row__body">
					<h2 class="pc-row__title" id="put-away-h">Not in the kitchen yet</h2>
					<p class="pc-row__meta">{toPutAway}</p>
				</div>
				<a class="pc-btn pc-btn--sm" href="/food/pantry#add-item">Add to kitchen</a>
			</div>
		</section>
	{/if}

	{#if gate}
		<MoneyGate {gate} glance={false} />
	{:else if data.groceries.kind === 'refused'}
		<p class="pc-callout" role="alert">{data.groceries.message}</p>
	{:else if live}
		{#if !live.categoryIds.length}
			<section class="pc-empty" aria-labelledby="none-h">
				<h2 class="pc-empty__title" id="none-h">Choose your grocery categories</h2>
				<p class="pc-empty__body">Pick the categories your groceries go in; their transactions show up here.</p>
				<div class="pc-actions"><a class="pc-btn pc-btn--primary" href="/more/budget#groceries-h">Choose categories</a></div>
			</section>
		{:else}
			<p class="pc-row__meta intro">Grocery transactions from the last 180 days that aren't itemised yet. Prices you add feed recipe costs; package size and unit are needed, nothing is guessed.</p>
			<ul class="pc-card is-flush pc-list">
				{#each live.items as item (item.transactionId)}
					<li class="pc-row item">
						<a class="pc-row__body" href={`/money/groceries/${encodeURIComponent(item.transactionId)}`}>
							<span class="pc-row__title">{item.payee || 'No payee'}</span>
							<span class="pc-row__meta">{dayLabel(item.date)} · {item.accountName}{item.amountMilliunits !== item.transactionAmountMilliunits ? ` · groceries ${money(-item.amountMilliunits)} of ${money(-item.transactionAmountMilliunits)}` : ''}{item.memo ? ` · ${item.memo}` : ''}</span>
						</a>
						<span class="pc-row__trail pc-num">{money(-item.amountMilliunits)}</span>
						<form method="POST" action="?/skip" use:enhance={skip(item.payee || 'a purchase')}>
							<input type="hidden" name="transactionId" value={item.transactionId} />
							<button class="pc-btn pc-btn--sm" disabled={saving} aria-label={`Skip ${item.payee} on ${dayLabel(item.date)}`}>Skip</button>
						</form>
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
						{#if failedForm === `item:${item.transactionId}`}<p class="pc-error" role="alert">{failure}</p>{/if}
					</li>
				{:else}
					<li class="pc-row"><span class="pc-row__meta">Nothing to itemise. New grocery transactions show up here.</span></li>
				{/each}
			</ul>
		{/if}
	{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.intro {
		margin-bottom: var(--space-3);
	}
	.put-away {
		margin-bottom: var(--space-4);
	}
	.item {
		flex-wrap: wrap;
	}
	.item .pc-row__body {
		color: inherit;
		text-decoration: none;
		flex: 1 1 10rem;
		min-width: 0;
	}
	.pc-error {
		flex-basis: 100%;
	}
</style>
