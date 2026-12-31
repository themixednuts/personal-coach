<script lang="ts">
	import { enhance } from '$app/forms';
	import { Check, Ellipsis } from '@lucide/svelte';
	import { clockTime } from '#lib/dates.js';
	import { saying, takeAction, takenAt, taking, type Takeable } from './take.js';

	/**
	 * One shake or supplement: a tap logs it as usual, and behind the dots are another amount, once
	 * more and taking it back. Once it was taken, the row says so and one tap no longer logs it.
	 */
	let {
		item,
		from,
		numbers = false,
		edit
	}: {
		item: Takeable;
		/** Where a plain post goes back to. */
		from: string;
		/** Its calories and protein too. */
		numbers?: boolean;
		/** Its form. */
		edit?: string;
	} = $props();

	const done = $derived(takenAt(item));
	const only = $derived(item.kind === 'supplement' && item.parts[0]?.amount ? item.parts[0] : null);
	const known = $derived(
		numbers && item.kind === 'shake'
			? [item.values.calories === null ? null : `${Math.round(item.values.calories)} kcal`, item.values.proteinG === null ? null : `${Math.round(item.values.proteinG)} g protein`]
			: []
	);
	const about = $derived([item.amount, ...known].filter(Boolean).join(' · '));
	let row = $state<HTMLElement>();
	const back = () => row?.querySelector<HTMLElement>('summary');
	const titleId = $props.id();
</script>

{#snippet fields()}
	<input type="hidden" name="id" value={item.id} />
	<input type="hidden" name="requestId" value={item.requestId} />
	<input type="hidden" name="seen" value={item.taken.length} />
	<input type="hidden" name="from" value={from} />
{/snippet}

<li bind:this={row}>
	<div class="main">
		<span class="pc-row__body">
			<span class="pc-row__title" id={titleId}>{item.name}</span>
			{#if done}<span class="pc-row__sub done"><Check size={16} strokeWidth={2.5} aria-hidden="true" />{done}</span>{/if}
			{#if about && (!done || edit)}<span class="pc-row__sub">{about}</span>{/if}
		</span>
		{#if !done}
			<form method="POST" action={takeAction} use:enhance={taking(back)}>
				{@render fields()}
				<button class="pc-btn log" aria-label="Log {item.name}">Log</button>
			</form>
		{/if}
	</div>
	<details>
		<summary class="pc-iconbtn" aria-label="More for {item.name}"><Ellipsis size={20} aria-hidden="true" /></summary>
		<div class="more" role="group" aria-labelledby={titleId}>
			<form method="POST" action={takeAction} use:enhance={taking(back)}>
				{@render fields()}
				{#if done}<button class="pc-btn pc-btn--sm">Once more</button>{/if}
				<button class="pc-btn pc-btn--sm" name="servings" value="0.5">Half</button>
				{#if item.kind === 'shake'}<button class="pc-btn pc-btn--sm" name="servings" value="2">Two</button>{/if}
			</form>
			<form class="own" method="POST" action={takeAction} use:enhance={taking(back)}>
				{@render fields()}
				{#if only}<input type="hidden" name="of" value={only.amount} />{/if}
				<label class="pc-field">
					<span>Other amount</span>
					<input class="pc-num" name="amount" inputmode="decimal" autocomplete="off" required />
					<span class="pc-field__affix">{only ? (only.unit ?? '') : item.kind === 'shake' ? 'shakes' : 'servings'}</span>
				</label>
				<button class="pc-btn">Log</button>
			</form>
			{#if item.taken.length}
				<div class="back">
					{#each item.taken as one (one.id)}
						<form method="POST" action="/food/supplements?/untake" use:enhance={saying('Taken back.', "Couldn't take it back. Try again.")}>
							<input type="hidden" name="id" value={one.id} />
							<input type="hidden" name="from" value={from} />
							<button class="pc-btn pc-btn--sm pc-btn--plain">Take back {clockTime(one.at)}</button>
						</form>
					{/each}
				</div>
			{/if}
			{#if edit}<a class="pc-btn pc-btn--sm pc-btn--plain" href={edit}>Change or remove it</a>{/if}
		</div>
	</details>
	{#each item.tubs.filter((tub) => tub.low) as tub (tub.itemId)}
		<div class="tub">
			<span>{tub.left === 0 ? `${tub.name} is empty` : `About ${tub.left} ${tub.left === 1 ? 'serving' : 'servings'} of ${tub.name} left`}{tub.onList ? ', on your shopping list' : ''}</span>
			{#if !tub.onList}
				<form method="POST" action="/food/supplements?/buy" use:enhance={saying(`${tub.name} is on your shopping list.`, "Couldn't add it. Try again.")}>
					<input type="hidden" name="name" value={tub.name} />
					<input type="hidden" name="requestId" value={tub.requestId} />
					<input type="hidden" name="from" value={from} />
					<button class="pc-btn pc-btn--sm" aria-label="Add {tub.name} to the shopping list">Add to list</button>
				</form>
			{/if}
		</div>
	{/each}
</li>

<style>
	li {
		position: relative;
	}
	.main {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 68px;
		/* The dots are at the end of the row, and what they open is under it. */
		padding: var(--space-3) calc(var(--space-2) + 48px) var(--space-3) var(--space-4);
	}
	/* Log stands beside the dots, also when the text is taller. */
	.main > form {
		align-self: flex-start;
	}
	.done {
		display: flex;
		align-items: flex-start;
		gap: 6px;
		color: var(--positive-ink, var(--ink-2));
	}
	.done :global(svg) {
		flex: none;
		margin-top: 2px;
	}
	summary {
		position: absolute;
		top: 12px;
		right: var(--space-2);
		list-style: none;
	}
	summary::-webkit-details-marker {
		display: none;
	}
	.more {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		justify-items: start;
		gap: var(--space-3);
		padding: 0 var(--space-4) var(--space-3);
	}
	.more > form:first-child,
	.back {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.more .pc-btn {
		min-height: var(--tap);
	}
	.own {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		width: 100%;
		max-width: 26rem;
	}
	.own .pc-field {
		flex: 1;
		min-width: 0;
		padding-right: var(--space-3);
	}
	.tub {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		padding: 0 var(--space-4) var(--space-3);
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.tub .pc-btn {
		min-height: var(--tap);
	}
</style>
