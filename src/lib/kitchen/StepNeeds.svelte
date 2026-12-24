<script lang="ts">
	/**
	 * What the step on screen uses, in the amounts this cook makes. Only what its words make
	 * certain; an amount its words already give is left to them, unless more or less is made.
	 */
	import type { CookRecipe } from '#lib/server/cooking.js';
	import { capital } from '#lib/text.js';
	import { measuredText } from './amounts.js';

	let { recipe, step }: { recipe: CookRecipe; step: CookRecipe['steps'][number] } = $props();
	const scaled = $derived(recipe.scale !== 1);
	const needs = $derived(
		step.ingredients.flatMap((use) => {
			const line = recipe.ingredients.find((i) => i.position === use.position);
			return line && use.amount && (scaled || !use.stated) ? [{ ...use, amount: use.amount, name: capital(line.item ?? line.line) }] : [];
		})
	);
	const from = $derived(recipe.servings ? `${recipe.servings} ${recipe.servings === 1 ? 'serving' : 'servings'}` : 'the recipe as written');
	/** What of the words is still the recipe's. */
	const unchanged = $derived([step.statesAmount && 'amounts', step.timers.length && 'times'].filter(Boolean).join(' and '));
</script>

{#if needs.length}
	<ul class="needs" aria-label="For this step">
		{#each needs as need (need.position)}
			<li><span>{need.name}</span><b class="pc-num">{measuredText(need.amount)}{#if need.part}<span class="all">{" in all"}</span>{/if}</b></li>
		{/each}
	</ul>
{/if}
{#if scaled && unchanged}<p class="note">The {unchanged} in the text are for {from}.</p>{/if}

<style>
	.needs {
		display: grid;
		margin-top: var(--space-4);
		padding: var(--space-1) var(--space-3);
		border-radius: var(--radius-md);
		background: var(--surface-2);
		font-size: 17px;
		line-height: 24px;
	}
	li {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
		padding: 7px 0;
	}
	li + li {
		border-top: 1px solid var(--line);
	}
	li > span {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	b {
		flex: none;
		max-width: 55%;
		text-align: right;
	}
	.all {
		color: var(--ink-2);
		font-weight: 400;
	}
	.note {
		margin-top: var(--space-2);
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
</style>
