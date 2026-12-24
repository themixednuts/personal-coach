<script lang="ts">
	/**
	 * One ingredient's USDA match (Wave 2A). The candidates are the server's ranked suggestions;
	 * none is applied until the owner picks it. "Not this" rejects a food for good.
	 */
	import { enhance } from '$app/forms';
	import { capital } from '#lib/text.js';
	import { once } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const item = $derived(data.ingredient);
	const dataset = (id: string) => (id === 'fdcFoundation' ? 'Foundation' : id === 'fdcSrLegacy' ? 'SR Legacy' : id);
</script>

<svelte:head><title>{capital(item.name)} · Ingredient matches</title></svelte:head>

<div class="page ingredient">
	<PageHeader title={capital(item.name)} back={{ href: '/food/ingredients', label: 'Matches' }} />
	<p class="pc-row__meta">Used in {item.recipeCount} {item.recipeCount === 1 ? 'recipe' : 'recipes'}</p>

	<section aria-labelledby="match-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="match-h">USDA food</h2></div>
		<div class="pc-card is-flush">
			<div class="pc-row is-fact">
				<span class="pc-row__body">
					<span class="pc-row__title">{item.link ? item.link.food.description : 'No match'}</span>
					<span class="pc-row__meta">
						{item.link
							? `${dataset(item.link.food.sourceId)} · ${item.link.origin === 'owner' ? 'chosen by you' : 'matched by name'}${item.link.food.retired ? ' · retired from USDA' : ''}`
							: 'Recipes using it count it as not counted, so their nutrition stays unknown.'}
					</span>
				</span>
				{#if item.link}
					<form method="POST" action="?/reject" use:enhance={once()}>
						<input type="hidden" name="fdcId" value={item.link.food.fdcId} />
						<input type="hidden" name="requestId" value={data.requestId} />
						<button class="pc-btn pc-btn--sm" aria-label="Not this food: {item.link.food.description}">Not this</button>
					</form>
				{/if}
			</div>
		</div>
	</section>

	{#if form?.message}<p class="pc-section-note" role="status">{form.message}</p>{/if}

	<section aria-labelledby="candidates-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="candidates-h">Candidates</h2><span class="pc-sh__meta">{item.candidates.length}</span></div>
		{#if item.candidates.length}
			<ul class="pc-card is-flush pc-list">
				{#each item.candidates as food (food.fdcId)}
					<li class="pc-row candidate">
						<span class="pc-row__body">
							<span class="pc-row__title">{food.description}</span>
							<span class="pc-row__meta">{dataset(food.sourceId)}{food.category ? ` · ${food.category}` : ''}</span>
						</span>
						<div class="buttons">
							<form method="POST" action="?/reject" use:enhance={once()}>
								<input type="hidden" name="fdcId" value={food.fdcId} />
								<input type="hidden" name="requestId" value={crypto.randomUUID()} />
								<button class="pc-btn pc-btn--sm" aria-label="Not this: {food.description}">Not this</button>
							</form>
							<form method="POST" action="?/use" use:enhance={once()}>
								<input type="hidden" name="fdcId" value={food.fdcId} />
								<input type="hidden" name="requestId" value={crypto.randomUUID()} />
								<button class="pc-btn pc-btn--sm pc-btn--primary" aria-label="Use {food.description}">Use this</button>
							</form>
						</div>
					</li>
				{/each}
			</ul>
		{:else}
			<p class="pc-section-note">
				{data.usdaOn
					? 'No USDA food answers to this name yet.'
					: 'No candidates: USDA FoodData Central is off. Turn on a dataset on the Ingredient matches screen.'}
			</p>
		{/if}
	</section>

	{#if item.rejected.length}
		<section aria-labelledby="rejected-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="rejected-h">Rejected</h2></div>
			<ul class="pc-card is-flush pc-list">
				{#each item.rejected as food (food.fdcId)}
					<li class="pc-row"><span class="pc-row__body"><span class="pc-row__title">{food.description}</span></span></li>
				{/each}
			</ul>
		</section>
	{/if}
</div>

<style>
	.ingredient {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
	}
	.candidate {
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.candidate .pc-row__body {
		flex: 1 1 12rem;
		min-width: 0;
	}
	.buttons {
		display: flex;
		gap: var(--space-2);
	}
	.pc-row__title {
		overflow-wrap: anywhere;
	}
</style>
