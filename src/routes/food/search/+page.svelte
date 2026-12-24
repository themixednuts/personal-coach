<script lang="ts">
	import { ChevronRight, CookingPot, Search } from '@lucide/svelte';
	import { cuisineLabel } from '#lib/recipes.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
	const href = (page: number) => `/food/search?q=${encodeURIComponent(data.q)}${page > 1 ? `&page=${page}` : ''}`;
	// What was asked for, until another search is typed.
	const asked = $derived(data.q);
	let typed = $derived(asked);
	const first = $derived((data.page - 1) * data.pageSize + 1);
</script>

<svelte:head><title>{data.q ? `${data.q} · ` : ''}Search recipes · Cook</title></svelte:head>

<div class="page">
	<PageHeader title="Search recipes" back={{ href: '/food/cook', label: 'Cook' }} />

	<form method="GET" role="search" class="pc-search search" data-sveltekit-keepfocus>
		<Search size={18} aria-hidden="true" />
		<label class="pc-sr" for="dish-q">Search recipes</label>
		<!-- svelte-ignore a11y_autofocus (the search screen exists to type a query) -->
		<input id="dish-q" type="search" name="q" bind:value={typed} placeholder="Dish or ingredient" autocomplete="off" autofocus={!data.q} />
	</form>

	{#if data.results === undefined}
		<div class="pc-empty is-row">
			<span class="pc-empty__icon"><Search size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">Search is unavailable</p>
			<p class="pc-empty__body">The recipe service didn't answer. Try again in a moment.</p>
		</div>
	{:else if data.results === null}
		<p class="pc-section-note">Search names and ingredients across the library. Cook ranks its first page by your pantry.</p>
	{:else if data.results.length === 0}
		<div class="pc-empty is-row">
			<span class="pc-empty__icon"><CookingPot size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">No dishes match</p>
			<p class="pc-empty__body">Try a shorter word or one ingredient.</p>
		</div>
	{:else}
		<section class="pc-section" aria-labelledby="results-h">
			<h2 class="pc-sh" id="results-h">
				Dishes <span class="pc-num" aria-live="polite">{first}–{first + data.results.length - 1} of {data.total}</span>
			</h2>
			<ul class="pc-card is-flush pc-list">
				{#each data.results as dish (dish.id)}
					{@const best = dish.variations[0]}
					<li>
						<a class="pc-row" href="/food/recipes/{encodeURIComponent(best?.id ?? dish.id)}">
							<span class="pc-thumb is-sm"><CookingPot size={20} aria-hidden="true" /></span>
							<span class="pc-row__body">
								<span class="pc-row__title">{dish.name}</span>
								<span class="pc-row__sub">
									{[dish.cuisine ? cuisineLabel(dish.cuisine) : null, best?.totalMinutes ? `${best.totalMinutes} min` : null, best?.sourceName ?? best?.variationLabel]
										.filter(Boolean)
										.join(' · ')}
								</span>
								{#if dish.variationCount > 1}<span class="pc-row__meta">{dish.variationCount} variations</span>{/if}
							</span>
							<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
						</a>
					</li>
				{/each}
			</ul>
			{#if data.pages > 1}
				<nav class="pager" aria-label="Result pages">
					{#if data.page > 1}<a class="pc-btn" href={href(data.page - 1)} rel="prev">Previous</a>{/if}
					<span class="pc-num">Page {data.page} of {data.pages}</span>
					{#if data.page < data.pages}<a class="pc-btn" href={href(data.page + 1)} rel="next">Next</a>{/if}
				</nav>
			{/if}
		</section>
	{/if}
</div>

<style>
	.search {
		margin-bottom: var(--space-4);
	}
	.pager {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: var(--space-3);
		margin-top: var(--space-4);
		color: var(--ink-2);
		font-size: 13px;
	}
</style>
