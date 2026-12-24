<script lang="ts">
	import {
		Ban,
		ChevronDown,
		ChevronLeft,
		ChevronRight,
		ChevronsLeft,
		ChevronsRight,
		Dumbbell,
		Search,
		Star
	} from '@lucide/svelte';
	import { areaLabel, areas, equipmentLabel } from '#lib/fitness/labels.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { BackSheet } from '#lib/sheets/back.svelte.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import type { PageProps } from './$types.js';

	/** The exercise library (derived from the v2 search field, chips and list cards). */
	let { data }: PageProps = $props();
	let timer: ReturnType<typeof setTimeout> | undefined;

	/** Same URL shape as the server's. A filter change leaves `page` out, so it starts at page 1. */
	function href(change: Record<string, string | null>) {
		const query = new URLSearchParams();
		const next = { q: data.q || null, muscle: data.muscle, equipment: data.equipment, page: null, ...change };
		for (const [key, value] of Object.entries(next)) if (value) query.set(key, value);
		const text = query.toString();
		return text ? `/train/exercises?${text}` : '/train/exercises';
	}
	const pageHref = (page: number) => href({ page: page > 1 ? String(page) : null });

	// Search as you type; the form still submits on Enter without JavaScript.
	function oninput(event: Event) {
		const form = (event.currentTarget as HTMLInputElement).form;
		clearTimeout(timer);
		timer = setTimeout(() => form?.requestSubmit(), 250);
	}

	const first = $derived((data.page - 1) * data.pageSize + 1);
	const last = $derived(first + data.items.length - 1);
	const filtered = $derived(!!(data.q || data.muscle || data.equipment));
	const fmt = (n: number) => new Intl.NumberFormat('en-US').format(n);
	const equipmentIds = Object.keys(equipmentLabel);

	const muscles = new BackSheet('muscle-filter');
	const gear = new BackSheet('equipment-filter');
</script>

<svelte:head><title>Exercises · Train</title></svelte:head>

<div class="page library">
	<PageHeader
		title="Exercises"
		subtitle="{fmt(data.total)} {filtered ? (data.total === 1 ? 'match' : 'matches') : 'exercises'}"
		back={{ href: '/train', label: 'Train' }}
	/>

	<form class="pc-search" method="GET" role="search" data-sveltekit-keepfocus data-sveltekit-replacestate data-sveltekit-noscroll>
		<Search size={18} aria-hidden="true" />
		<label class="pc-sr" for="exercise-q">Search exercises</label>
		<input id="exercise-q" type="search" name="q" value={data.q} placeholder="Search" {oninput} autocomplete="off" />
		{#if data.muscle}<input type="hidden" name="muscle" value={data.muscle} />{/if}
		{#if data.equipment}<input type="hidden" name="equipment" value={data.equipment} />{/if}
	</form>

	<nav class="pc-chips filters" aria-label="Filters">
		<a class="pc-chip" class:is-on={data.muscle} href="#muscle-filter">
			{data.muscle ? areaLabel[data.muscle] : 'Muscle'}
			<ChevronDown size={16} aria-hidden="true" />
		</a>
		<a class="pc-chip" class:is-on={data.equipment} href="#equipment-filter">
			{data.equipment ? equipmentLabel[data.equipment] : 'Equipment'}
			<ChevronDown size={16} aria-hidden="true" />
		</a>
		{#if filtered}<a class="pc-btn pc-btn--sm pc-btn--plain clear" href="/train/exercises" data-sveltekit-replacestate>Clear filters</a>{/if}
	</nav>

	{#if data.items.length}
		{#if data.pages > 1}
			<p class="pc-section-note range pc-num" aria-live="polite">{fmt(first)}–{fmt(last)} of {fmt(data.total)}</p>
		{/if}
		<ul class="pc-card is-flush pc-list moves">
			{#each data.items as exercise (exercise.id)}
				{@const pref = data.prefs[exercise.id]}
				<li>
					<a class="pc-row" href="/train/exercises/{exercise.id}">
						<span class="pc-thumb">
							<Dumbbell size={18} aria-hidden="true" />
							{#if exercise.thumbnailUrl}
								<img src={exercise.thumbnailUrl} alt="" width="48" height="48" loading="lazy" decoding="async" onerror={(e) => e.currentTarget.remove()} />
							{/if}
						</span>
						<span class="pc-row__body">
							<span class="pc-row__title">{exercise.name}</span>
							<span class="pc-row__sub">
								{exercise.primaryAreas.map((a) => areaLabel[a] ?? a).join(', ')}{exercise.equipment.length
									? ` · ${exercise.equipment.map((e) => equipmentLabel[e] ?? e).join(', ')}`
									: ''}
							</span>
						</span>
						{#if pref === 'prefer'}<Star size={16} class="pref" aria-label="Preferred" />{/if}
						{#if pref === 'exclude'}<Ban size={16} class="pref" aria-label="Excluded" />{/if}
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
			{/each}
		</ul>
		{#if data.pages > 1}
			{@const atStart = data.page === 1}
			{@const atEnd = data.page === data.pages}
			<nav class="pager" aria-label="Pages">
				{#snippet step(target: number, disabled: boolean, label: string, rel: string | undefined, Icon: typeof ChevronLeft)}
					{#if disabled}
						<span class="pc-iconbtn off" aria-hidden="true"><Icon size={20} /></span>
					{:else}
						<a class="pc-iconbtn is-filled" href={pageHref(target)} {rel} aria-label={label}><Icon size={20} aria-hidden="true" /></a>
					{/if}
				{/snippet}
				{@render step(1, atStart, 'First page', undefined, ChevronsLeft)}
				{@render step(data.page - 1, atStart, 'Previous page', 'prev', ChevronLeft)}
				<span class="pc-footnote pc-num page-of">Page {fmt(data.page)} of {fmt(data.pages)}</span>
				{@render step(data.page + 1, atEnd, 'Next page', 'next', ChevronRight)}
				{@render step(data.pages, atEnd, 'Last page', undefined, ChevronsRight)}
			</nav>
		{/if}
	{:else}
		<div class="pc-empty">
			<span class="pc-empty__icon"><Search size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">No matching exercises</p>
			<p class="pc-empty__body">Try another word, or clear the filters.</p>
			{#if filtered}<div class="pc-actions"><a class="pc-btn" href="/train/exercises">Clear filters</a></div>{/if}
		</div>
	{/if}
</div>

<Sheet id="muscle-filter" title="Muscle" bind:open={muscles.open}>
	<div class="pc-chips">
		<a class="pc-chip" data-sveltekit-replacestate href={href({ muscle: null })} aria-current={!data.muscle ? 'true' : undefined}>All</a>
		{#each areas as area (area)}
			<a class="pc-chip" data-sveltekit-replacestate href={href({ muscle: area })} aria-current={data.muscle === area ? 'true' : undefined}>{areaLabel[area]}</a>
		{/each}
	</div>
</Sheet>

<Sheet id="equipment-filter" title="Equipment" bind:open={gear.open}>
	<div class="pc-chips">
		<a class="pc-chip" data-sveltekit-replacestate href={href({ equipment: null })} aria-current={!data.equipment ? 'true' : undefined}>All</a>
		{#each equipmentIds as id (id)}
			<a class="pc-chip" data-sveltekit-replacestate href={href({ equipment: id })} aria-current={data.equipment === id ? 'true' : undefined}>{equipmentLabel[id]}</a>
		{/each}
	</div>
</Sheet>

<style>
	.filters {
		align-items: center;
		margin: var(--space-3) 0 var(--space-4);
	}
	.clear {
		margin-inline-start: auto;
	}
	.pc-list :global(.pref) {
		flex: none;
		color: var(--ink-3);
	}
	/* Wide screens: a grid of pictures instead of a long list. */
	@media (min-width: 60rem) {
		.pc-card.moves {
			display: grid;
			grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
			gap: var(--space-4);
			overflow: visible;
			border-radius: 0;
			background: none;
			box-shadow: none;
		}
		.moves > li {
			position: relative;
			overflow: hidden;
			border: 0;
			border-radius: var(--radius-lg);
			background: var(--surface);
			box-shadow: var(--shadow-card);
		}
		.moves .pc-row {
			flex-direction: column;
			align-items: stretch;
			gap: 0;
			height: 100%;
			padding: 0;
		}
		.moves .pc-thumb {
			width: 100%;
			height: auto;
			aspect-ratio: 16 / 10;
			border-radius: 0;
		}
		.moves .pc-row__body {
			padding: var(--space-3) 14px 14px;
		}
		.moves .pc-row__title {
			font-size: 15px;
			line-height: 20px;
		}
		.moves .pc-row__sub {
			font-size: 13px;
			line-height: 18px;
		}
		.moves :global(.pc-row__chev) {
			display: none;
		}
		.moves :global(.pref) {
			position: absolute;
			top: var(--space-2);
			right: var(--space-2);
			box-sizing: content-box;
			padding: 6px;
			border-radius: var(--radius-full);
			background: var(--surface);
			color: var(--ink-2);
		}
	}
	.range {
		padding: 0 var(--space-1) var(--space-2);
	}
	.pager {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: var(--space-1);
		margin-top: var(--space-4);
	}
	.pager .off {
		opacity: 0.35;
		cursor: default;
	}
	.page-of {
		padding-inline: var(--space-2);
	}
</style>
