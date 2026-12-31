<script lang="ts">
	import { enhance } from '$app/forms';
	import { goto } from '$app/navigation';
	import { Check, CookingPot, ExternalLink, ShoppingCart, Timer } from '@lucide/svelte';
	import { macroFitText, nutritionGap, recipeFacts, variationName, wholeDishText } from '#lib/recipes.js';
	import { capital } from '#lib/text.js';
	import { once } from '#lib/ui/action.js';
	import { foodName } from '#lib/foods-avoided.js';
	import Feeds from '#lib/kitchen/Feeds.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { useWebMcp } from '#lib/webmcp/use.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * A dish (StDish): picture, facts, what is on hand line by line, nutrition per serving when the
	 * recipe page states it, steps, and Cook. Prices and nutrition count only known values.
	 */
	let { data, form }: PageProps = $props();
	const recipe = $derived(data.recipe);
	const b = $derived(data.breakdown);
	// WebMCP: "I cooked this" for the recipe on screen (the owner confirms in the app).
	useWebMcp(
		() => (data.cookable ? ['complete_recipe_cook'] : []),
		() => ({ recipeId: recipe.id })
	);
	// Effective nutrition (Wave 2A): one basis, never mixed; unknown is never zero.
	const nutrition = $derived(recipe.nutrition);
	const per = $derived(nutrition.perServing);
	const atLeast = $derived(per ? null : (nutrition.computed?.atLeastPerServing ?? null));
	const gap = $derived(nutritionGap(nutrition));
	const estimate = $derived(recipe.estimate);
	/** All of the dish: nobody says how many it feeds. */
	const all = $derived(!!estimate && !estimate.portions && per?.kcal == null);
	const each = (value: number | null) => (value === null || !estimate?.portions ? value : value / estimate.portions);
	const usda = $derived(!!estimate || (nutrition.basis === 'computed' && !!nutrition.computed?.counted.length));
	const missingReason: Record<string, string> = {
		noIngredientMatch: 'Not matched to an ingredient',
		noFdcFood: 'No USDA food matched',
		noQuantity: 'No amount',
		unitNeedsWeight: 'Needs a weight',
		ambiguousPortion: 'Size unclear'
	};
	const cookHref = $derived(`/food/recipes/${encodeURIComponent(recipe.id)}/cook`);
	const round = (n: number) => new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 }).format(n);
	const money = (cents: number) => `$${(cents / 100).toFixed(2)}`;

	const notCountedLabel = { optional: 'Optional', garnish: 'Garnish', staple: 'Staple', toTaste: 'To taste' } as const;

	/** Each line's pantry state, by position, when the server's breakdown is known. */
	function mark(position: number) {
		if (!b) return null;
		const missing = b.missing.find((m) => m.position === position);
		if (missing) {
			const price = 'costCents' in missing && typeof missing.costCents === 'number' ? money(missing.costCents) : 'No price on file';
			return { on: false, note: `${missing.state === 'short' ? 'Short' : 'Missing'} · ${price}`, hot: true };
		}
		const skipped = b.notCounted.find((m) => m.position === position);
		if (skipped) return { on: false, note: `${notCountedLabel[skipped.reason]} · not counted`, hot: false };
		if (b.amountUnknown.some((m) => m.position === position)) return { on: true, note: 'On hand · amount unknown', hot: false };
		return { on: true, note: null, hot: false };
	}
	const toBuy = $derived.by(() => {
		if (!b) return null;
		if (!b.missing.length) return { value: '$0', note: 'Nothing to buy' };
		if (b.costCents !== null && !b.unpricedCount) return { value: money(b.costCents), note: 'To buy' };
		if (b.pricedCents) return { value: `≥ ${money(b.pricedCents)}`, note: 'To buy' };
		return { value: 'Unknown', note: 'To buy' };
	});
	const nutrients = $derived.by(() => {
		if (estimate)
			return [
				{ label: 'Energy', value: per?.kcal ?? each(estimate.kcal), unit: 'kcal' },
				{ label: 'Protein', value: each(estimate.proteinG), unit: 'g' }
			];
		const values = per ?? atLeast;
		return values
			? [
					{ label: 'Energy', value: values.kcal, unit: 'kcal' },
					{ label: 'Protein', value: values.proteinG, unit: 'g' },
					{ label: 'Carbs', value: values.carbsG, unit: 'g' },
					{ label: 'Fat', value: values.fatG, unit: 'g' }
				]
			: [];
	});
	const protein = $derived(per?.proteinG ?? each(estimate?.proteinG ?? null));
	const fits = $derived(macroFitText(b?.macroFit ?? null) ?? wholeDishText(b?.wholeDish ?? null));
	/** What it makes. An own version keeps the original's words, which no longer say how much. */
	const madeText = $derived(recipe.derivedFromRecipeId ? (recipe.servings ? `serves ${recipe.servings}` : '') : (recipe.yieldText ?? ''));
</script>

<svelte:head><title>{recipe.name} · Cook</title></svelte:head>

<div class="page recipe">
	<PageHeader title={recipe.name} back={{ href: '/food/cook', label: 'Cook' }} />

	<div class="pc-cols">
		<div>
			<div class="pc-dish__img hero" class:is-green={!recipe.imageUrl}>
				<CookingPot size={recipe.imageUrl ? 34 : 26} strokeWidth={1.6} aria-hidden="true" />
				{#if recipe.imageUrl}
					<img src={recipe.imageUrl} alt="" width="1200" height="750" decoding="async" />
				{:else}
					<span class="pc-pill pc-dish__badge">No photo</span>
				{/if}
			</div>
			<div class="pc-tags facts">
				{#each recipeFacts(recipe) as fact (fact)}<span class="pc-pill">{fact}</span>{/each}
			</div>

			{#if recipe.avoided.length}
				<p class="pc-callout" role="note">Has {recipe.avoided.map((food) => foodName(food).toLowerCase()).join(', ')}, which you leave out.</p>
			{/if}
			{#if recipe.variations.length > 1}
				<nav class="pc-chips is-scroll variations" aria-label="Variations of {recipe.dishName}">
					{#each recipe.variations as v (v.id)}
						<a class="pc-chip" href="/food/recipes/{encodeURIComponent(v.id)}" aria-current={v.id === recipe.id ? 'page' : undefined}>{variationName(v)}</a>
					{/each}
				</nav>
			{/if}

			<dl class="pc-card pc-triad summary" class:is-pair={data.numbersOff}>
				<div>
					<dd class="pc-stat__value">{b ? `${b.haveCount}/${b.needCount}` : '—'}</dd>
					<dt class="pc-stat__label">On hand</dt>
				</div>
				<div>
					<dd class="pc-stat__value" class:is-unknown={!toBuy || toBuy.value === 'Unknown'}>{toBuy?.value ?? 'Unknown'}</dd>
					<dt class="pc-stat__label">{toBuy?.note ?? 'To buy'}</dt>
				</div>
				{#if !data.numbersOff}<div>
					<dd class="pc-stat__value" class:is-unknown={protein === null} class:is-about={protein !== null && estimate}>{protein === null ? 'Unknown' : `${estimate ? 'about ' : ''}${round(protein)} g`}</dd>
					<dt class="pc-stat__label">Protein / {all ? 'whole dish' : 'serving'}</dt>
				</div>{/if}
			</dl>
			<p class="pc-section-note">
				{fits ? `${fits}. ` : ''}{data.numbersOff ? 'Prices' : 'Prices and nutrition'} count only known values.{!b ? ' On-hand marks show once this recipe appears in suggestions.' : ''}
			</p>
			{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}
			{#if recipe.servings === null}
				<div class="pc-card serves"><Feeds recipeId={recipe.id} name="it" /></div>
			{:else if recipe.servingsSaid}
				<details class="pc-card serves">
					<summary>You said it feeds {recipe.servings}</summary>
					<Feeds recipeId={recipe.id} name="it" said={recipe.servings} />
				</details>
			{/if}
			{#if data.cookable}<a class="pc-btn pc-btn--lg pc-btn--primary start" href={cookHref}>{data.cookingStep ? `Go on cooking, step ${data.cookingStep}` : 'Start cooking'}</a>{/if}
			{#if data.toBuy}
				<form
					class="to-list"
					method="POST"
					action="?/toList"
					use:enhance={once(() => ({ result }) =>
						showToast(
							result.type === 'success' || result.type === 'failure' ? String(result.data?.message) : 'No connection. Try again in a moment.',
							result.type === 'success' ? { label: 'See it', run: () => goto('/food/shopping') } : undefined
						))}
				>
					<button class="pc-btn pc-btn--lg"><ShoppingCart size={18} aria-hidden="true" />Add {data.toBuy} missing to the shopping list</button>
				</form>
			{/if}

			<section aria-labelledby="ingredients-h">
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="ingredients-h">Ingredients</h2>
					<span class="pc-sh__meta">{b ? `${b.haveCount} of ${b.needCount} on hand` : madeText}</span>
				</div>
				<ul class="pc-card is-flush pc-list">
					{#each recipe.ingredients as ingredient, index (index)}
						{@const m = mark(index)}
						<li class="pc-row ingredient">
							{#if m}
								<span class="pc-radio" class:is-on={m.on} role="img" aria-label={m.on ? 'On hand' : (m.note ?? 'Not on hand')}>
									{#if m.on}<Check size={14} strokeWidth={3} aria-hidden="true" />{/if}
								</span>
							{/if}
							<span class="pc-row__body">
								<span class="pc-row__title">{capital(ingredient.item ?? ingredient.line)}</span>
								{#if m?.note}<span class="pc-row__meta" class:hot={m.hot}>{m.note}</span>{/if}
								{#if ingredient.note}<span class="pc-row__meta">{ingredient.note}</span>{/if}
							</span>
							{#if ingredient.item && ingredient.quantity !== null}
								<span class="pc-row__trail">{ingredient.line.replace(ingredient.item, '').trim()}</span>
							{/if}
						</li>
					{/each}
				</ul>
			</section>
		</div>

		<div>
			{#if !data.numbersOff}<section aria-labelledby="facts-h">
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="facts-h">{all ? 'The whole dish' : 'Per serving'}</h2>
					<span class="pc-sh__meta">{nutrition.servings ? `serves ${nutrition.servings}` : 'Servings not set'}</span>
				</div>
				<dl class="pc-card is-flush">
					{#each nutrients as n (n.label)}
						<div class="pc-row is-fact">
							<dt class="pc-row__meta">{n.label}</dt>
							<dd>
								{#if n.value === null}<span class="pc-unknown">unknown</span>{:else}{estimate ? 'about ' : atLeast ? 'at least ' : ''}<span class="pc-num">{round(n.value)}</span>
									{n.unit}{/if}
							</dd>
						</div>
					{:else}
						<div class="pc-row is-fact">
							<dt class="pc-row__meta">Values</dt>
							<dd><span class="pc-unknown">unknown</span></dd>
						</div>
					{/each}
				</dl>
				{#if estimate}<p class="pc-section-note">Worked out from the ingredients and USDA foods.{all ? ' The recipe doesn’t say how many it feeds: when you cooked it, Coach asks how much of it you ate.' : ''}</p>{:else if nutrition.label && (per || atLeast)}<p class="pc-section-note">{nutrition.label}{atLeast ? ' · counted lines only' : ''}.</p>{/if}
				{#if gap && !estimate}<p class="pc-section-note">{gap}</p>{/if}
				{#if nutrition.otherBasisNote}<p class="pc-section-note">{nutrition.otherBasisNote}</p>{/if}
				{#if !estimate && nutrition.computed?.missing.length}
					<details class="pc-card uncounted">
						<summary>Not counted ({nutrition.computed.missing.length})</summary>
						<ul class="pc-list">
							{#each nutrition.computed.missing as m (m.position)}
								<li class="pc-row">
									<span class="pc-row__body">
										<span class="pc-row__title">{capital(m.line)}</span>
										<span class="pc-row__meta">{missingReason[m.reason] ?? m.reason}</span>
									</span>
									{#if m.ingredientId && m.reason === 'noFdcFood'}
										<a class="pc-btn pc-btn--sm" href="/food/ingredients/{encodeURIComponent(m.ingredientId)}">Match</a>
									{/if}
								</li>
							{/each}
						</ul>
					</details>
				{/if}
				{#if usda}
					<p class="pc-section-note credit">U.S. Department of Agriculture, Agricultural Research Service. FoodData Central, 2026. fdc.nal.usda.gov.</p>
				{/if}
			</section>{/if}

			<section aria-labelledby="steps-h">
				<div class="pc-sh"><h2 class="pc-sh__title" id="steps-h">Steps</h2><span class="pc-sh__meta">{recipe.steps.length}</span></div>
				<ol class="pc-card is-flush pc-list">
					{#each recipe.steps as step, index (index)}
						<li class="pc-row step">
							<span class="pc-circle">{index + 1}</span>
							<span class="pc-row__body">
								{#if step.section && step.section !== recipe.steps[index - 1]?.section}<span class="pc-caption">{step.section}</span>{/if}
								<span class="text">{step.text}</span>
								{#if step.minutes}<span class="pc-row__meta mins"><Timer size={13} aria-hidden="true" /> {step.minutes} min</span>{/if}
							</span>
						</li>
					{/each}
				</ol>
			</section>

			<p class="pc-section-note credit">
				{#if recipe.sourceName}
					{#if recipe.sourceUrl}<a href={recipe.sourceUrl} rel="noreferrer">{recipe.sourceName}<ExternalLink size={12} aria-hidden="true" /></a
						>{:else}{recipe.sourceName}{/if}
				{/if}
			</p>

			<form method="POST" action="?/refuse" use:enhance={once()}>
				<input type="hidden" name="dishId" value={recipe.dishId} />
				{#if data.refused}<input type="hidden" name="again" value="1" />{/if}
				<button class="pc-btn pc-btn--plain">{data.refused ? 'Suggest this dish again' : 'Never suggest this dish'}</button>
			</form>
			{#if !recipe.builtIn}
				<form class="delete" method="POST" action="?/delete">

					<button class="pc-btn pc-btn--plain danger">Delete recipe</button>
				</form>
			{/if}
		</div>
	</div>
</div>


<style>
	.is-about {
		font-size: 18px;
		white-space: nowrap;
	}
	.summary.is-pair {
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	.serves {
		margin-top: var(--space-3);
	}
	details.serves {
		padding-block: 4px;
	}
	.serves > summary,
	.uncounted summary {
		min-height: var(--tap);
		align-content: center;
		cursor: pointer;
		font-weight: 600;
	}
	.uncounted {
		margin-top: var(--space-3);
		padding: 4px var(--space-4);
	}
	.uncounted[open] {
		padding-bottom: var(--space-3);
	}
	.hero {
		overflow: hidden;
		border-radius: var(--radius-lg);
	}
	/* No photo: a short strip says so, and the recipe starts where you can see it. */
	.hero.is-green {
		display: flex;
		justify-content: center;
		gap: var(--space-3);
		aspect-ratio: auto;
		height: 72px;
	}
	.hero.is-green .pc-dish__badge {
		position: static;
	}
	.hero:not(.is-green) {
		background: var(--surface-3);
	}
	.facts {
		margin-top: var(--space-3);
	}
	.variations {
		margin-top: var(--space-3);
	}
	.summary {
		margin-top: var(--space-4);
		padding: var(--space-1) 0;
	}
	.summary > div {
		display: flex;
		flex-direction: column-reverse;
		justify-content: flex-end;
	}
	.summary dd {
		margin: 0;
	}
	.summary .is-unknown {
		font-size: 18px;
	}
	.ingredient {
		min-height: 56px;
	}
	.hot {
		color: var(--accent);
		font-weight: 600;
	}
	.pc-row__trail {
		font-size: 14px;
		font-weight: 600;
		text-align: right;
	}
	.step {
		align-items: start;
	}
	.text {
		display: block;
		font-size: 15px;
		line-height: 21px;
	}
	.mins {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
	}
	dd {
		margin: 0;
		font-weight: 600;
	}
	.credit a {
		display: inline-flex;
		align-items: center;
		gap: 0.2em;
		color: inherit;
	}
	.delete {
		display: grid;
		justify-items: center;
		gap: var(--space-2);
		margin-top: var(--space-6);
	}
	.danger {
		color: var(--danger);
	}
	.start {
		margin-top: var(--space-4);
	}
	.to-list {
		margin-top: var(--space-2);
	}
	.to-list button {
		width: 100%;
	}
</style>
