<script lang="ts">
	import { enhance } from '$app/forms';
	import { Minus, Plus } from '@lucide/svelte';
	import { monthDay, noon } from '#lib/dates.js';
	import type { PantryItem } from '#lib/server/pantry.js';
	import { unitFor } from '#lib/text.js';
	import { amountText, bare } from './amounts.js';
	import type { Changes } from './changes.svelte.js';
	import { isCounted, placeLabel, places } from './shelf.js';

	/** One batch's quick corrections: each is one tap, saves itself and can be undone. */
	let {
		item,
		requestId,
		changes,
		exact = false
	}: {
		item: PantryItem;
		requestId: string;
		changes: Changes;
		/** Also type an amount for things that are counted, and in another unit. */
		exact?: boolean;
	} = $props();
	const counted = $derived(isCounted(item));
	const unit = $derived(bare(item.unit) ? '' : unitFor(2, item.unit));
</script>

{#snippet known()}
	<input type="hidden" name="id" value={item.id} />
	<input type="hidden" name="version" value={item.version} />
	<input type="hidden" name="requestId" value={requestId} />
	<input type="hidden" name="have" value={item.quantity ?? ''} />
{/snippet}

<div class="batch">
	{#if counted}
		<form class="stepper" method="POST" action="/food/pantry?/change" use:enhance={changes.submit()}>
			{@render known()}
			<!-- The last one is All gone, so the minus stops at one. -->
			<button class="pc-iconbtn" name="do" value="less" disabled={item.quantity! <= 1} aria-label="Used one {item.name}"><Minus size={20} aria-hidden="true" /></button>
			<span class="count pc-num" aria-live="polite">{amountText(item)}</span>
			<button class="pc-iconbtn" name="do" value="more" aria-label="One more {item.name}"><Plus size={20} aria-hidden="true" /></button>
		</form>
	{/if}
	{#if !counted || exact}
		{#key `${item.id}:${item.version}`}
			<form class="amount" method="POST" action="/food/pantry?/change" use:enhance={changes.submit()}>
				{@render known()}
				<label class="pc-field">
					<span>{exact ? 'Amount' : 'There is about'}</span>
					<input class="pc-num" name="quantity" inputmode="decimal" autocomplete="off" defaultValue={item.quantity ?? ''} placeholder="not known" aria-label="How much {item.name} there is{unit ? `, in ${unit}` : ''}" />
					{#if unit && !exact}<span class="pc-field__affix">{unit}</span>{/if}
				</label>
				{#if exact && !item.cookId}
					<label class="pc-field unit">
						<span>Unit</span>
						<input name="unit" maxlength="20" autocomplete="off" defaultValue={item.unit} />
					</label>
				{/if}
				{#if !counted}<input type="hidden" name="approximate" value="1" />{/if}
				<button class="pc-btn pc-btn--primary" name="do" value="amount">Save</button>
			</form>
		{/key}
	{/if}
	<form class="quick" method="POST" action="/food/pantry?/change" use:enhance={changes.submit()}>
		{@render known()}
		<div class="pc-chips">
			<button class="pc-chip" name="do" value="there">Still there</button>
			{#if item.quantity && (!counted || item.quantity === 1)}<button class="pc-chip" name="do" value="half">About half left</button>{/if}
			{#if item.openedOn}
				<span class="pc-footnote opened">Opened {monthDay(noon(item.openedOn))}</span>
			{:else if !item.cookId}
				<button class="pc-chip" name="do" value="open">Opened today</button>
			{/if}
		</div>
		<div class="pc-seg" role="group" aria-label="Kept in">
			{#each places as place (place.id)}
				<button name="do" value={place.id} aria-pressed={item.location === place.id} disabled={item.location === place.id}>{placeLabel(place.id)}</button>
			{/each}
		</div>
		<div class="end">
			<button class="pc-btn pc-btn--lg" name="do" value="threwOut">Threw it out</button>
			<button class="pc-btn pc-btn--lg" name="do" value="gone">All gone</button>
		</div>
	</form>
</div>

<style>
	.batch,
	.quick {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.stepper {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 4px;
		border-radius: var(--radius-full);
		background: var(--surface);
		box-shadow: var(--shadow-card);
	}
	.stepper button {
		width: 52px;
		height: 52px;
	}
	.stepper button:disabled {
		opacity: 0.35;
	}
	.count {
		font-size: 18px;
		font-weight: 700;
	}
	.amount {
		display: flex;
		flex-wrap: wrap;
		align-items: end;
		gap: var(--space-2);
	}
	.amount > .pc-field {
		flex: 20 1 9rem;
		min-width: 0;
	}
	.amount > .unit {
		flex: 10 1 7rem;
	}
	/* Alone on a line, it fills it. */
	.amount > .pc-btn {
		flex: 1 0 auto;
		height: 52px;
	}
	/* Where it is now: pressed, not greyed out. */
	.pc-seg button:disabled {
		opacity: 1;
		cursor: default;
	}
	.opened {
		align-self: center;
	}
	.end {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--space-2);
	}
</style>
