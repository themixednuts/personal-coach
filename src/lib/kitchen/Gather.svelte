<script lang="ts">
	/**
	 * Before the first step: how much to make, and everything it needs, to tick off as it lands on
	 * the counter. The ticks stay in this tab; nothing in the kitchen changes until it is cooked.
	 */
	import { onMount } from 'svelte';
	import type { CookRecipe } from '#lib/server/cooking.js';
	import { capital } from '#lib/text.js';
	import { measuredText } from './amounts.js';
	import Feeds from './Feeds.svelte';
	import Making from './Making.svelte';
	import { pantryNote } from './needs.js';

	let {
		recipe,
		scale,
		cookId,
		onmake
	}: { recipe: CookRecipe; scale: number; cookId: string; onmake: (scale: number) => void } = $props();

	const key = $derived(`coach:gather:${recipe.id}`);
	let ticked = $state<number[]>([]);
	onMount(() => {
		ticked = JSON.parse(sessionStorage.getItem(key) ?? '[]');
	});
	function tick(position: number, on: boolean) {
		ticked = on ? [...ticked, position] : ticked.filter((p) => p !== position);
		sessionStorage.setItem(key, JSON.stringify(ticked));
	}
	const scaled = $derived(recipe.scale !== 1);
	const waiting = $derived(Math.abs(scale - recipe.scale) > 0.001);
	const sections = $derived(
		recipe.ingredients.reduce<{ name: string | null; lines: CookRecipe['ingredients'][number][] }[]>((all, line) => {
			if (all.at(-1)?.name !== line.section || !all.length) all.push({ name: line.section, lines: [] });
			all.at(-1)!.lines.push(line);
			return all;
		}, [])
	);
	const from = $derived(recipe.servings ? `${recipe.servings} ${recipe.servings === 1 ? 'serving' : 'servings'}` : 'the recipe as written');
</script>

<!-- Else it is asked at the end, by how much of it they ate. -->
{#if recipe.servings === null && !recipe.ofDish}<div class="pc-card"><Feeds recipeId={recipe.id} name="it" /></div>{/if}
<Making {scale} servings={recipe.servings} {cookId} {onmake} />
{#if scaled}
	<p class="pc-callout">
		Only the amounts change. Times, temperatures and pan size are still for {from}:
		{recipe.scale > 1 ? 'more food can need a bigger pan, or two, and longer.' : 'less food can be done sooner, so check early.'}
	</p>
{/if}

<div class="needs" aria-busy={waiting} class:waiting>
	{#each sections as section, at (at)}
		{#if section.name}<h3 class="pc-caption">{section.name}</h3>{/if}
		<ul class="pc-card is-flush pc-list">
			{#each section.lines as line (line.position)}
				{@const note = pantryNote(line)}
				<li>
					<label class="pc-row">
						<input type="checkbox" class="tick" checked={ticked.includes(line.position)} onchange={(event) => tick(line.position, event.currentTarget.checked)} />
						<span class="pc-row__body">
							<span class="pc-row__title">{capital(line.item ?? line.line)}{#if line.amount && line.note}<span class="how">, {line.note}</span>{/if}</span>
							{#if note}<span class="pc-row__meta" class:hot={line.pantry.status === 'none' || line.pantry.status === 'short'}>{note}</span>{/if}
							{#if scaled && line.amount}<span class="pc-row__meta">Recipe: {line.item ? line.line.replace(line.item, '').trim() || line.line : line.line}</span>{/if}
						</span>
						{#if line.amount}<b class="pc-num amount">{measuredText(line.amount)}</b>{/if}
					</label>
				</li>
			{/each}
		</ul>
	{/each}
</div>

<style>
	.needs {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		transition: opacity 120ms;
	}
	.waiting {
		opacity: 0.5;
	}
	h3 {
		margin-top: var(--space-2);
	}
	label {
		min-height: 56px;
		cursor: pointer;
	}
	.tick {
		flex: none;
		width: 26px;
		height: 26px;
		margin: 0;
		accent-color: var(--done);
	}
	label:has(:checked) .pc-row__title,
	label:has(:checked) .amount {
		color: var(--ink-2);
		text-decoration: line-through;
	}
	@media (min-width: 60rem) {
		ul {
			display: grid;
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
	}
	.how {
		color: var(--ink-2);
		font-weight: 400;
	}
	.amount {
		flex: none;
		max-width: 45%;
		font-size: 17px;
		text-align: right;
	}
	.hot {
		color: var(--accent);
		font-weight: 600;
	}
</style>
