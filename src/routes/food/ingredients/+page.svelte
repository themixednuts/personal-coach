<script lang="ts">
	/**
	 * Ingredient matches (Wave 2A). The USDA datasets' state as it is (off, loading, loaded,
	 * failed), and each ingredient's USDA food. Nothing is matched without a rule or the owner.
	 */
	import { enhance } from '$app/forms';
	import { ChevronRight } from '@lucide/svelte';
	import { capital } from '#lib/text.js';
	import { once } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	// What was asked for, until another search is typed.
	const asked = $derived(data.q);
	let typed = $derived(asked);

	const tabs = [
		{ id: 'unlinked', label: 'No match' },
		{ id: 'linked', label: 'Matched' },
		{ id: 'owner', label: 'Chosen by you' },
		{ id: 'all', label: 'All' }
	] as const;
	const href = (status: string, from = 0) => {
		const query = new URLSearchParams({ status });
		if (data.q) query.set('q', data.q);
		if (from) query.set('from', String(from));
		return `/food/ingredients?${query}`;
	};
	const count = (n: number | null) => (n === null ? '' : new Intl.NumberFormat('en-US').format(n));
	const anyOn = $derived(data.usda.some((s) => s.enabled));
	const state = (s: (typeof data.usda)[number]) =>
		!s.enabled
			? 'Off'
			: s.status === 'running'
				? `Loading${s.phase ? ` · ${s.phase}` : ''}${s.done !== null ? ` · ${count(s.done)}${s.total ? ` of ${count(s.total)}` : ''}` : ''}`
				: s.status === 'succeeded'
					? `Loaded · ${count(s.itemCount)} foods`
					: s.status === 'failed'
						? `Failed${s.error ? `: ${s.error}` : ''}`
						: s.status === 'interrupted'
							? 'Paused'
							: 'On · not loaded yet';
</script>

<svelte:head><title>Ingredient matches · Personal Coach</title></svelte:head>

<div class="page ingredients">
	<PageHeader title="Ingredient matches" back={{ href: '/more', label: 'More' }} />

	<section aria-labelledby="usda-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="usda-h">USDA FoodData Central</h2></div>
		{#if !data.libraryKnown}
			<p class="pc-section-note">The library's state is unavailable right now.</p>
		{:else}
			{#if !anyOn}
				<p class="pc-callout">
					USDA nutrition is off. Recipes can't compute their nutrition from ingredients until a dataset is loaded. Loading downloads
					it to your coach server.
				</p>
			{/if}
			<ul class="pc-card is-flush pc-list">
				{#each data.usda as source (source.id)}
					<li class="pc-row source">
						<span class="pc-row__body">
							<span class="pc-row__title">{source.name}</span>
							<span class="pc-row__meta">{state(source)}{source.license ? ` · ${source.license}` : ''}</span>
						</span>
						{#if !source.enabled || source.status === 'failed' || source.status === 'interrupted'}
							<form method="POST" action="?/load" use:enhance={once()}>
								<input type="hidden" name="source" value={source.id} />
								<input type="hidden" name="version" value={source.version} />
								<input type="hidden" name="requestId" value={data.requestId} />
								<button class="pc-btn pc-btn--sm">{source.enabled ? 'Load again' : 'Turn on and load'}</button>
							</form>
						{/if}
					</li>
				{/each}
			</ul>
			{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}
			{#if anyOn}<p class="pc-section-note">U.S. Department of Agriculture, Agricultural Research Service. FoodData Central, 2026. fdc.nal.usda.gov.</p>{/if}
		{/if}
	</section>

	<section aria-labelledby="list-h">
		<div class="pc-sh">
			<h2 class="pc-sh__title" id="list-h">Ingredients</h2>
			<span class="pc-sh__meta">{count(data.page.total)}</span>
		</div>
		<nav class="pc-seg filters" aria-label="Show">
			{#each tabs as tab (tab.id)}
				<a href={href(tab.id)} aria-current={data.status === tab.id ? 'page' : undefined}>{tab.label}</a>
			{/each}
		</nav>
		<form class="pc-field search" method="GET" role="search">
			<input type="hidden" name="status" value={data.status} />
			<label class="pc-sr" for="ingredient-q">Search ingredients</label>
			<input id="ingredient-q" name="q" bind:value={typed} placeholder="Search ingredients" autocomplete="off" />
		</form>
		{#if data.page.items.length}
			<ul class="pc-card is-flush pc-list">
				{#each data.page.items as item (item.id)}
					<li>
						<a class="pc-row" href="/food/ingredients/{encodeURIComponent(item.id)}">
							<span class="pc-row__body">
								<span class="pc-row__title">{capital(item.name)}</span>
								<span class="pc-row__meta">
									{item.link ? `${item.link.food.description}${item.link.origin === 'owner' ? ' · chosen by you' : ''}` : 'No USDA food'} ·
									{item.recipeCount}
									{item.recipeCount === 1 ? 'recipe' : 'recipes'}
								</span>
							</span>
							<ChevronRight size={18} aria-hidden="true" />
						</a>
					</li>
				{/each}
			</ul>
			<nav class="pager" aria-label="Pages">
				{#if data.offset > 0}<a class="pc-btn pc-btn--sm" href={href(data.status, Math.max(0, data.offset - data.pageSize))}>Previous</a>{/if}
				{#if data.page.nextOffset !== null}<a class="pc-btn pc-btn--sm" href={href(data.status, data.page.nextOffset)}>Next</a>{/if}
			</nav>
		{:else}
			<p class="pc-section-note">No ingredients here{data.q ? ` for “${data.q}”` : ''}.</p>
		{/if}
	</section>
</div>

<style>
	.source {
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.source .pc-row__body {
		flex: 1 1 12rem;
		min-width: 0;
	}
	.filters {
		margin-bottom: var(--space-2);
		overflow-x: auto;
	}
	.search {
		margin-bottom: var(--space-3);
	}
	.search input {
		text-align: left;
	}
	.pager {
		display: flex;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.pc-row__meta {
		overflow-wrap: anywhere;
	}
</style>
