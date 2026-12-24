<script lang="ts">
	/**
	 * What one grocery trip bought: each item with its price and package size (both needed; a
	 * price without a size can't cost a recipe). Saved prices are dated the day of the purchase.
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { goto } from '$app/navigation';
	import { dayLabel } from '#lib/money/labels.js';
	import { money } from '#lib/money.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { keepTyping } from '#lib/ui/typing.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const drafts = $derived(form && 'drafts' in form ? form.drafts : null);
	const failure = $derived(form && 'message' in form ? String(form.message) : null);
	let saving = $state(false);
	const save: SubmitFunction = () => {
		saving = true;
		return async ({ result, update }) => {
			try {
				if (result.type === 'success' && result.data && 'count' in result.data) {
					showToast(`Saved ${result.data.count} ${result.data.count === 1 ? 'price' : 'prices'}.`);
					await goto('/money/groceries', { refreshAll: true });
				} else await update({ reset: false });
			} finally {
				saving = false;
			}
		};
	};
</script>

<svelte:head><title>{data.item.payee} · Grocery prices</title></svelte:head>

<div class="page narrow">
	<PageHeader title={data.item.payee || 'Groceries'} back={{ href: '/money/groceries', label: 'Grocery prices' }} />
	<p class="pc-row__meta">{dayLabel(data.item.date)} · {data.item.accountName} · groceries {money(-data.item.amountMilliunits)}{data.item.memo ? ` · ${data.item.memo}` : ''}</p>

	<form class="pc-card lines" method="POST" action="?/save" {@attach keepTyping(data.item.transactionId)} use:enhance={save}>
		<input type="hidden" name="requestId" value={data.requestId} />
		<input type="hidden" name="date" value={data.item.date} />
		<div class="head" aria-hidden="true"><span>Item</span><span>Price</span><span>Size</span><span>Unit</span></div>
		{#each Array.from({ length: data.rows }, (_, i) => i) as i (i)}
			{@const d = drafts?.[i]}
			<fieldset class="line">
				<legend class="pc-sr">Item {i + 1}</legend>
				<input name={`name${i}`} maxlength="80" placeholder={i === 0 ? 'Rice' : ''} aria-label={`Item ${i + 1}`} autocomplete="off" defaultValue={d?.name ?? ''} />
				<input class="pc-num" name={`price${i}`} inputmode="decimal" placeholder={i === 0 ? '3.49' : ''} aria-label={`Item ${i + 1} price ($)`} autocomplete="off" defaultValue={d?.price ?? ''} />
				<input class="pc-num" name={`amount${i}`} inputmode="decimal" placeholder={i === 0 ? '907' : ''} aria-label={`Item ${i + 1} package size`} autocomplete="off" defaultValue={d?.amount ?? ''} />
				<input name={`unit${i}`} maxlength="20" placeholder={i === 0 ? 'g' : ''} aria-label={`Item ${i + 1} unit`} autocomplete="off" list="units" defaultValue={d?.unit ?? ''} />
			</fieldset>
		{/each}
		<datalist id="units">{#each ['g', 'kg', 'ml', 'l', 'oz', 'lb', 'each', 'can'] as u (u)}<option value={u}></option>{/each}</datalist>
		{#if failure}<p class="error" role="alert">{failure}</p>{/if}
		<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>{saving ? 'Saving…' : 'Save prices'}</button>
	</form>

	<form class="skip" method="POST" action="?/skip">
		<button class="pc-btn pc-btn--plain">Skip this transaction</button>
	</form>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.lines {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.head,
	.line {
		display: grid;
		grid-template-columns: minmax(0, 2.2fr) minmax(0, 1fr) minmax(0, 1fr) minmax(0, 0.9fr);
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		border: 0;
	}
	.head {
		color: var(--ink-3);
		font-size: 12px;
		font-weight: 650;
	}
	.line input {
		min-width: 0;
		min-height: var(--tap);
		padding: 0 var(--space-2);
		border-radius: var(--radius-sm);
		border: 1px solid var(--line);
		background: var(--surface);
		color: var(--ink);
		font: inherit;
	}
	.skip {
		margin-top: var(--space-3);
	}
	.error {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
</style>
