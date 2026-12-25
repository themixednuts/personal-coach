<script lang="ts">
	import { enhance, type SubmitFunction } from '$app/forms';
	import { page } from '$app/state';
	import { ChevronRight, CookingPot, GraduationCap, Link, Search, SlidersHorizontal, X } from '@lucide/svelte';
	import DishCard from '#lib/kitchen/DishCard.svelte';
	import { costText, macroFitText, meals, recipeFacts, type Meal, type Suggestion } from '#lib/recipes.js';
	import { goto } from '$app/navigation';
	import AskCard from '#lib/ui/AskCard.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { chooseInSheet, closeSheet } from '#lib/ui/sheet.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * Food · Cook (StKitchen): a short page of dishes ranked by what is on hand, as dish cards.
	 * Ranking, coverage, cost and fit are the server's (`/v1/recipes/suggest`); nothing is estimated.
	 */
	let { data, form }: PageProps = $props();

	const deleted = $derived(page.url.searchParams.get('deleted'));
	const suggestions = $derived(data.suggestions);
	const filters = $derived(data.filters);
	// The meal the server ranked for (its clock picks one when none is chosen).
	const shownMeal = $derived(filters.meal ?? (meals.includes(suggestions?.meal as Meal) ? (suggestions?.meal as Meal) : null));
	// A ranking only means something once at least one dish has something on hand.
	const ranked = $derived(!!suggestions?.items.some((s) => s.breakdown.haveCount > 0));
	/** A meal or a limit is chosen, so other dishes may still use what there is. */
	const narrowed = $derived(!!data.pantryCount && !!(shownMeal || filters.cookNow || filters.quick));
	const mealLabel: Record<string, string> = { breakfast: 'Breakfast', lunch: 'Lunch', dinner: 'Dinner', snack: 'Snack' };

	/** The Cook view's URL with one filter changed; filters reset the page. */
	function cookHref(change: { meal?: Meal | null; now?: boolean; quick?: boolean; from?: number; uses?: null }) {
		const next = {
			meal: change.meal !== undefined ? change.meal : filters.meal,
			now: change.now ?? filters.cookNow,
			quick: change.quick ?? !!filters.quick,
			from: change.from ?? filters.offset,
			uses: change.uses === null ? null : filters.uses
		};
		const query = new URLSearchParams();
		if (next.uses) query.set('uses', next.uses);
		if (next.meal) query.set('meal', next.meal);
		if (next.now) query.set('now', '1');
		if (next.quick) query.set('quick', '30');
		if (next.from) query.set('from', String(next.from));
		const text = query.toString();
		return text ? `/food/cook?${text}` : '/food/cook';
	}

	/** The card's fact lines: what is missing (with known prices), protein fit, uncounted lines. */
	function lines(s: Suggestion) {
		const out: string[] = [];
		const missing = s.breakdown.missing;
		if (missing.length) {
			const names = missing.slice(0, 2).map((m) => m.key ?? m.line);
			const more = missing.length > 2 ? ` +${missing.length - 2}` : '';
			out.push(`Missing ${names.join(', ')}${more}`);
		}
		// Cost from prices the owner actually paid (Wave 2A); absent when none is known.
		const cost = costText(s.breakdown);
		if (cost) out.push(cost);
		const fit = macroFitText(s.breakdown.macroFit);
		if (fit) out.push(fit);
		const nc = notCounted(s);
		if (nc) out.push(nc);
		if (s.variationCount > 1) out.push(`Best of ${s.variationCount} versions${s.variationLabel ? `: ${s.variationLabel}` : ''}`);
		return out;
	}
	/**
	 * Staple and to-taste lines are left out of coverage. Staples are named when the line contains
	 * one of the owner's staples; otherwise (and for to-taste lines) only a count is shown.
	 */
	function notCounted(s: Suggestion) {
		const list = s.breakdown.notCounted.filter((n) => n.reason === 'staple' || n.reason === 'toTaste');
		if (!list.length) return null;
		const staples = data.staples?.pantryStaples ?? [];
		const named = list.map((n) =>
			n.reason === 'staple'
				? staples.find((st) => new RegExp(`\\b${st.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\b`, 'i').test(n.line))
				: undefined
		);
		if (named.every(Boolean)) return `Not counted: ${[...new Set(named)].join(', ')}`;
		const staple = list.filter((n) => n.reason === 'staple').length;
		const taste = list.length - staple;
		return [staple ? `${staple} ${staple === 1 ? 'staple' : 'staples'}` : '', taste ? `${taste} to taste` : '']
			.filter(Boolean)
			.join(' · ')
			.concat(' not counted');
	}
	// Cuisine first (marked when it is one the owner boosts), then servings; time is on the picture.
	function tags(s: Suggestion) {
		const boosted = s.breakdown.preferredCuisineRank !== null && !!(s.cuisine || s.area);
		return recipeFacts(s)
			.filter((f) => !f.endsWith(' min'))
			.map((text, i) => (i === 0 && boosted ? { text: `${text} · boosted`, tone: 'protein' as const } : { text }));
	}
	const servingsUnknown = $derived(!!suggestions?.items.length && suggestions.items.every((s) => s.servings === null));
	const card = (s: Suggestion, i: number, showCoverage: boolean) => ({
		href: `/food/recipes/${encodeURIComponent(s.id)}`,
		name: s.name,
		imageUrl: s.imageUrl,
		tint: i,
		minutes: s.totalMinutes,
		have: showCoverage ? s.breakdown.haveCount : null,
		need: showCoverage ? s.breakdown.needCount : null,
		lines: lines(s),
		tags: tags(s),
		wide: true
	});

	/** Another filter, with the sheet still open for the next one. */
	function choose(event: MouseEvent, href: string) {
		if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return;
		event.preventDefault();
		void chooseInSheet(href);
	}

	// ---- Import ----
	let importing = $state(false);
	const importDraft = $derived(form?.import);
	const importSubmit: SubmitFunction = () => {
		importing = true;
		return async ({ result, update }) => {
			try {
				if (result.type === 'redirect') await closeSheet();
				await update();
			} finally {
				importing = false;
			}
		};
	};
</script>

<svelte:head><title>Cook · Food</title></svelte:head>

{#snippet chip(href: string, label: string, on: boolean)}
	<a class="pc-chip" {href} aria-current={on ? 'true' : undefined} onclick={(event) => choose(event, href)}>{label}</a>
{/snippet}

<div class="page cook">
	<div class="pc-searchrow">
		<form class="pc-search" method="GET" action="/food/search" role="search">
			<Search size={18} aria-hidden="true" />
			<label class="pc-sr" for="dish-q">Search dishes</label>
			<input id="dish-q" type="search" name="q" placeholder="Search dishes" autocomplete="off" />
		</form>
		<a class="pc-iconbtn is-filled" href="#cook-filters" aria-label="Filters"><SlidersHorizontal size={20} aria-hidden="true" /></a>
		<a class="pc-iconbtn is-filled" href="#import-recipe" aria-label="Import recipe from a link"><Link size={20} aria-hidden="true" /></a>
	</div>

	<nav class="pc-chips is-scroll filters" aria-label="Filters">
		{#if data.usesName}
			<a class="pc-chip" href={cookHref({ uses: null, from: 0 })} aria-current="true" aria-label="With {data.usesName}: show every dish" data-sveltekit-noscroll data-sveltekit-replacestate>With {data.usesName.toLowerCase()}<X size={14} aria-hidden="true" /></a>
		{/if}
		{#each meals as meal (meal)}
			{@render chip(cookHref({ meal: shownMeal === meal ? null : meal, from: 0 }), mealLabel[meal], shownMeal === meal)}
		{/each}
		{@render chip(cookHref({ now: !filters.cookNow, from: 0 }), 'Nothing to buy', filters.cookNow)}
		{@render chip(cookHref({ quick: !filters.quick, from: 0 }), '30 min or less', !!filters.quick)}
	</nav>
	<p class="pc-section-note rule">
		Most on hand first, then cost, fit, cuisine and time.
		{#if suggestions?.leftOut}<a href="/goals/foods">{suggestions.leftOut} left out</a> for foods you avoid.{:else}Nothing is hidden.{/if}
	</p>
	{#if data.askFoods}
		<AskCard
			title="Anything you don't eat?"
			body="Suggestions leave it out, for an allergy or just taste."
			answer={{ label: 'Choose foods', href: '/goals/foods' }}
			dismiss={{ label: 'I eat everything', action: '/goals/foods?/nothing' }}
		/>
	{/if}

	{#if deleted}
		<form class="pc-card undo-row" method="POST" action="?/restoreRecipe" role="status">
			<span>Recipe deleted.</span>
			<input type="hidden" name="id" value={deleted} />
			<button class="pc-btn pc-btn--sm">Undo</button>
		</form>
	{/if}

	{#if !suggestions}
		<div class="pc-empty is-row">
			<span class="pc-empty__icon"><CookingPot size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">Suggestions are unavailable</p>
			<p class="pc-empty__body">The recipe service didn't answer.</p>
			<div class="pc-actions"><a class="pc-btn" href={page.url.pathname + page.url.search}>Try again</a></div>
		</div>
	{:else if data.usesName && !suggestions.total}
		<div class="pc-empty is-row">
			<span class="pc-empty__icon"><CookingPot size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">No dish here needs {data.usesName.toLowerCase()}</p>
			<div class="pc-actions"><a class="pc-btn" href={cookHref({ uses: null, meal: null, now: false, quick: false, from: 0 })}>Show every dish</a></div>
		</div>
	{:else if !ranked}
		<!-- Nothing matches the pantry yet, so an order would mean nothing. -->
		<div class="pc-empty is-row">
			<span class="pc-empty__icon"><CookingPot size={24} aria-hidden="true" /></span>
			{#if narrowed}
				<p class="pc-empty__title">No {shownMeal ? mealLabel[shownMeal].toLowerCase() : 'dish'} here uses what you have</p>
				<div class="pc-actions">
					<a class="pc-btn pc-btn--primary" href={cookHref({ meal: null, now: false, quick: false, from: 0 })}>Look at every meal</a>
					<a class="pc-btn" href="/food/search">Search recipes</a>
				</div>
			{:else}
				<p class="pc-empty__title">{data.pantryCount ? 'Nothing on hand matches yet' : 'Nothing in your pantry yet'}</p>
				<p class="pc-empty__body">
					Suggestions rank by what you have. {data.pantryCount
						? 'None of your items match a recipe line yet.'
						: 'Scan or add a few items and the list sorts itself.'}
				</p>
				<div class="pc-actions">
					<a class="pc-btn pc-btn--primary" href="/food/pantry#add-item">Add to pantry</a>
					<a class="pc-btn" href="/food/search">Search recipes</a>
				</div>
			{/if}
		</div>
		{#if suggestions.items.length}
			<section aria-labelledby="unranked-h">
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="unranked-h">{mealLabel[shownMeal ?? 'dinner'] ?? 'Recipe'} ideas</h2>
					<span class="pc-sh__meta">not ranked yet</span>
				</div>
				<ul class="pc-shelf is-grid">
					{#each suggestions.items.slice(0, 4) as s, i (s.dishId)}<li><DishCard {...card(s, i, false)} /></li>{/each}
				</ul>
			</section>
		{/if}
	{:else}
		<section aria-labelledby="ranked-h">
			<div class="pc-sh">
				<h2 class="pc-sh__title" id="ranked-h">{shownMeal ? mealLabel[shownMeal] : 'Any meal'} · by what you have</h2>
				<span class="pc-sh__meta">{suggestions.offset + 1}–{suggestions.offset + suggestions.items.length} of {suggestions.total}</span>
			</div>
			<ul class="pc-shelf is-grid">
				{#each suggestions.items as s, i (s.dishId)}
					<li>
						<DishCard {...card(s, i, true)} />
					</li>
				{/each}
			</ul>
			{#if servingsUnknown}<p class="pc-section-note">Servings aren’t set for these recipes yet, so calorie fit is left out.</p>{/if}
			<nav class="pc-actions pager" aria-label="Suggestion pages">
				{#if suggestions.offset > 0}
					<a class="pc-btn" href={cookHref({ from: Math.max(0, suggestions.offset - suggestions.limit) })} rel="prev">Previous</a>
				{/if}
				{#if suggestions.nextOffset !== null}
					<a class="pc-btn" href={cookHref({ from: suggestions.nextOffset })} rel="next">Next {suggestions.limit}</a>
				{/if}
			</nav>
		</section>
	{/if}

	<div class="pc-card is-flush learn"><a class="pc-row" href="/food/lessons">
		<span class="pc-row__lead"><GraduationCap size={20} aria-hidden="true" /></span>
		<span class="pc-row__body"><span class="pc-row__title">Cooking lessons</span><span class="pc-row__meta">Heat, cutting, and when it’s cooked</span></span>
		<span class="pc-row__chev"><ChevronRight size={18} aria-hidden="true" /></span>
	</a></div>
</div>

<Sheet id="cook-filters" title="Filters">
	<p class="pc-caption group">Meal</p>
	<div class="pc-chips">
		{@render chip(cookHref({ meal: null, from: 0 }), 'Any meal', !filters.meal)}
		{#each meals as meal (meal)}{@render chip(cookHref({ meal, from: 0 }), mealLabel[meal], filters.meal === meal)}{/each}
	</div>
	<p class="pc-caption group">Limits</p>
	<div class="pc-chips">
		{@render chip(cookHref({ now: !filters.cookNow, from: 0 }), 'Nothing to buy', filters.cookNow)}
		{@render chip(cookHref({ quick: !filters.quick, from: 0 }), '30 min or less', !!filters.quick)}
	</div>
</Sheet>

<Sheet id="import-recipe" title="Import recipe" initiallyOpen={!!importDraft}>
	<form class="composer" method="POST" action="?/import" use:enhance={importSubmit}>
		<input type="hidden" name="requestId" value={data.requestId} />
		<label class="pc-field">
			<span>Recipe URL</span>
			<input name="url" type="url" inputmode="url" required autocomplete="off" placeholder="https://" defaultValue={importDraft?.url ?? ''} />
		</label>
		{#if importDraft?.message}<p class="pc-error" role="alert">{importDraft.message}</p>{/if}
		<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={importing}>{importing ? 'Importing…' : 'Import'}</button>
	</form>
</Sheet>

<style>
	.filters {
		margin-top: var(--space-3);
	}
	.rule {
		padding-top: var(--space-2);
	}
	.undo-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-top: var(--space-4);
		padding-block: var(--space-2);
	}
	.pc-empty {
		margin-top: var(--space-5);
	}
	.learn {
		margin-top: var(--space-5);
	}
	.pager {
		justify-content: center;
	}
	.group {
		margin: var(--space-4) var(--space-1) var(--space-2);
	}
	.group:first-child {
		margin-top: 0;
	}
	.composer {
		display: grid;
		gap: var(--space-3);
	}
</style>
