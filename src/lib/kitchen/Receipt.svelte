<script lang="ts">
	import { enhance } from '$app/forms';
	import { page } from '$app/state';
	import { Check } from '@lucide/svelte';
	import type { Cook } from '#lib/server/cooking.js';
	import type { PantryItem } from '#lib/server/pantry.js';
	import { capital } from '#lib/text.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { amountText, measuredText } from './amounts.js';
	import { Changes, sayChange } from './changes.svelte.js';
	import HowMuch from './HowMuch.svelte';
	import { isGone } from './shelf.js';

	/**
	 * What a finished cook did: the diary, each thing it took from the kitchen and what it couldn't,
	 * what ran out, leftovers to keep, and undoing all of it.
	 */
	let {
		cook,
		leftovers,
		ranOut,
		requestId,
		justSaved
	}: {
		cook: Cook;
		leftovers: readonly PantryItem[];
		ranOut: readonly { name: string; listed: boolean }[];
		requestId: string;
		justSaved: boolean;
	} = $props();
	const changes = new Changes();
	const receipt = $derived(cook.receipt!);
	const undone = $derived(cook.undoneAt !== null);
	const kept = $derived(cook.taken.filter((line) => line.kept));
	const toLookAt = $derived(receipt.pantrySkipped.filter((s) => s.batches.length));
	const others = $derived(receipt.pantrySkipped.filter((s) => !s.batches.length));
	const left = $derived(leftovers.filter((item) => !isGone(item)));
	const toKeep = $derived(Math.max(0, (receipt.servingsMade ?? 0) - (receipt.servingsEaten ?? 0)));
	const servings = (n: number) => `${n} ${n === 1 ? 'serving' : 'servings'}`;
	/** All of the dish and how much of it was eaten, where nobody says how many it feeds. */
	const dish = $derived(receipt.foodLogEntry?.ofDish ?? null);
	const unanswered = $derived(!!dish && dish.share === null);
	/** What is in the diary, and how sure it is. */
	const logged = $derived.by(() => {
		const { foodLogEntry: entry, servingsEaten } = receipt;
		if (unanswered) return page.data.numbersOff ? 'It is in the diary.' : 'It is in the diary. Its calories and protein stay unknown until you say how much of it you ate.';
		const what = servingsEaten === null ? (entry?.portion ?? '') : servings(servingsEaten);
		const word = entry?.source === 'estimate' ? 'about ' : '';
		const numbers = page.data.numbersOff || !entry ? [] : [entry.calories === null ? 'calories not known' : `${word}${entry.calories.toLocaleString('en-US')} kcal`, entry.proteinG === null ? 'protein not known' : `${word}${entry.proteinG} g protein`];
		return `${what} ${servingsEaten === null || servingsEaten === 1 ? 'is' : 'are'} in the diary${word ? ' as an estimate' : ''}${numbers.length ? `: ${numbers.join(', ')}` : ''}.`;
	});
	const why: Record<string, string> = {
		notInPantry: 'Not in the kitchen',
		noQuantity: 'No amount in the recipe',
		noMatchKey: 'Not matched to anything',
		staple: 'Staples',
		toTaste: 'To taste',
		optional: 'Optional',
		garnish: 'Garnish'
	};
	const leftOut = $derived(
		Object.entries(why).flatMap(([reason, label]) => {
			const names = others.filter((s) => s.reason === reason).map((s) => s.item ?? s.line);
			return names.length ? [`${label}: ${names.join(', ')}.`] : [];
		})
	);
	const byHand = $derived(
		`/food?${new URLSearchParams({ name: cook.recipeName, portion: receipt.servingsEaten === null ? '' : servings(receipt.servingsEaten) })}#log-food`
	);
	const itemHref = (id: string) => `/food/pantry/${encodeURIComponent(id)}`;
</script>

{#if undone}
	<p class="pc-callout">
		{cook.taken.some((line) => line.returned) ? 'What it took is back in the kitchen.' : 'Nothing went back to the kitchen.'}
	</p>
	{#if kept.length}
		<ul class="pc-card is-flush pc-list">
			{#each kept as line (line.itemId)}
				<li class="pc-row"><span class="pc-row__body"><a class="pc-row__title" href={itemHref(line.itemId)}>{capital(line.name)}</a><span class="pc-row__meta">{line.kept}</span></span></li>
			{/each}
		</ul>
	{/if}
{:else}
	{#if justSaved}<p class="saved"><Check size={18} strokeWidth={3} aria-hidden="true" />Saved. Enjoy.</p>{/if}
	<p class="pc-callout">
		{receipt.foodLogged
			? logged
			: `Not in the diary. ${receipt.foodSkippedReason ?? ''}`}
		{receipt.scale === 1 ? '' : receipt.servingsMade ? `You made ${receipt.servingsMade} ${receipt.servingsMade === 1 ? 'serving' : 'servings'}.` : `You made ${measuredText({ quantity: receipt.scale, quantityMax: null, unit: null })} times the recipe.`}
		{receipt.deductPantry ? '' : 'The kitchen is as it was.'}
	</p>
	{#if !receipt.foodLogged}<a class="pc-btn" href={byHand}>Log it by hand</a>
	{:else if dish}
		{#if !page.data.numbersOff}
			{#snippet howMuch()}
				<form method="POST" action="?/ate" use:enhance={changes.submit()}>
					<input type="hidden" name="cook" value={cook.id} />
					<HowMuch usual={dish.usual} said={dish.share} />
				</form>
			{/snippet}
			{#if unanswered}{@render howMuch()}{:else}<details class="ate"><summary>Change how much you ate</summary>{@render howMuch()}</details>{/if}
		{/if}
	{:else}
		<details class="ate">
			<summary>Change how much you ate</summary>
			<form method="POST" action="?/ate" use:enhance={changes.submit()}>
				<input type="hidden" name="cook" value={cook.id} />
				<div class="pc-fields">
					<label class="pc-field"><span>Servings eaten</span><input class="pc-num" name="servingsEaten" inputmode="decimal" autocomplete="off" required defaultValue={receipt.servingsEaten} /></label>
					<label class="pc-field"><span>Servings it made</span><input class="pc-num" name="feeds" inputmode="decimal" autocomplete="off" defaultValue={receipt.servingsMade ?? ''} placeholder="not known" /></label>
				</div>
				<button class="pc-btn">Change</button>
			</form>
		</details>
	{/if}
	{#if receipt.pantryDeducted.length || toLookAt.length}
		<ul class="pc-card is-flush pc-list" aria-label="Taken from the kitchen">
			{#each receipt.pantryDeducted as d, i (i)}
				<li class="pc-row">
					<span class="pc-row__body">
						<a class="pc-row__title" href={itemHref(d.itemId)}>{capital(d.itemName)}</a>
						{#if d.basis}<span class="pc-row__meta">{d.basis}</span>{/if}
						{#if d.lowEnd}<span class="pc-row__meta">The lower amount in “{d.line}”</span>{/if}
					</span>
					<span class="took"><b class="pc-num">{amountText({ quantity: d.deducted, unit: d.unit, approximate: d.approximate })}</b><span class="pc-row__meta">{d.remaining ? `${amountText({ quantity: d.remaining, unit: d.unit })} left` : 'none left'}</span></span>
				</li>
			{/each}
			{#each toLookAt as s, i (i)}
				<li class="pc-row">
					<span class="pc-row__body">
						<a class="pc-row__title" href={itemHref(s.batches[0].id)}>{capital(s.batches[0].name)}</a>
						<span class="pc-row__meta hot">{s.reason === 'amountUnknown' ? 'Not taken: how much you have isn’t known' : `Not taken: it needed ${s.needed ? measuredText(s.needed) : `“${s.line}”`}`}</span>
					</span>
					<a class="pc-btn pc-btn--sm" href={itemHref(s.batches[0].id)} aria-label="Set how much {s.batches[0].name} is left">Set</a>
				</li>
			{/each}
		</ul>
	{/if}
	{#each receipt.pantryShort as s, i (i)}
		<p class="pc-section-note">You were {amountText({ quantity: s.short, unit: s.unit })} short of {s.item ?? `“${s.line}”`}.</p>
	{/each}
	{#if others.length}
		<div class="pc-section-note">
			<p>Not taken:</p>
			{#each leftOut as group (group)}<p>{group}</p>{/each}
		</div>
	{/if}

	{#if ranOut.length}
		<div class="pc-card is-flush pc-list" role="group" aria-label="Ran out">
			{#each ranOut as food (food.name)}
				<div class="pc-row">
					<span class="pc-row__body"><span class="pc-row__title">{capital(food.name)}</span><span class="pc-row__meta">Ran out</span></span>
					{#if food.listed}<span class="pc-row__meta">On your list</span>{:else}
						<form method="POST" action="?/ranOut" use:enhance={changes.submit()}>
							<input type="hidden" name="requestId" value={requestId} />
							<button class="pc-btn pc-btn--sm" name="name" value={food.name} aria-label="Add {food.name} to the shopping list">To shopping list</button>
						</form>
					{/if}
				</div>
			{/each}
		</div>
	{/if}

	{#if left.length}
		{#each left as item (item.id)}
			<a class="pc-card kept" href={itemHref(item.id)}>Leftovers: {amountText(item)} in the {item.location}</a>
		{/each}
	{:else if !leftovers.length}
		<form class="keep" method="POST" action="?/leftovers" use:enhance={changes.submit()}>
			<input type="hidden" name="requestId" value={requestId} />
			<input type="hidden" name="cook" value={cook.id} />
			<div class="pc-field"><label for="keep">Leftover servings</label><input id="keep" class="pc-num" name="servings" inputmode="decimal" autocomplete="off" required defaultValue={toKeep || ''} placeholder="0" /></div>
			<div class="places">
				<button class="pc-btn" name="location" value="fridge">To the fridge</button>
				<button class="pc-btn" name="location" value="freezer">To the freezer</button>
			</div>
		</form>
	{/if}
	{#if changes.problem}<p class="pc-error" role="alert">{changes.problem}</p>{/if}

	<div class="end">
		{#if cook.leftoversUsed}
			<p class="pc-section-note">Some of its leftovers were eaten or thrown out, so it can't be undone.</p>
		{:else}
			<form method="POST" action="?/undo" use:enhance={changes.submit(({ message }) => showToast(message ?? 'Undone.'))}>
				<button class="pc-btn pc-btn--lg" name="cook" value={cook.id}>Undo</button>
			</form>
		{/if}
		<a class="pc-btn pc-btn--lg pc-btn--primary" href="/food">Open the diary</a>
	</div>
{/if}

<style>
	/* As tall as a finger, without a taller row. */
	a.pc-row__title {
		margin-block: -11px;
		padding-block: 11px;
		color: inherit;
	}
	.saved {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		color: var(--done);
		font-weight: 600;
	}
	.ate summary {
		width: fit-content;
		min-height: var(--tap);
		align-content: center;
		color: var(--ink-2);
		cursor: pointer;
	}
	.ate form {
		display: grid;
		gap: var(--space-2);
	}
	.took {
		display: grid;
		justify-items: end;
		text-align: right;
	}
	.hot {
		color: var(--accent);
		font-weight: 600;
	}
	.kept {
		display: block;
		color: inherit;
		font-weight: 600;
	}
	.keep {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
	}
	.places,
	.end {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--space-2);
	}
	.end {
		grid-template-columns: auto minmax(0, 1fr);
		align-items: center;
	}
</style>
