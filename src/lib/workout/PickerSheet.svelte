<script lang="ts">
	import { untrack } from 'svelte';
	import { Search } from '@lucide/svelte';
	import { areaLabel } from '#lib/fitness/labels.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { sheetAbout } from '#lib/ui/sheet.svelte.js';
	import EditForm from './EditForm.svelte';
	import Thumb from './Thumb.svelte';
	import type { Workout } from './workout.svelte.js';

	/** Adds an exercise, or swaps one: the sheet is about that exercise, or `add`. */
	let { w }: { w: Workout } = $props();
	type Found = NonNullable<NonNullable<typeof w.data.picking>['found']>;
	const nothing: Found = { items: [], noGear: 0 };

	const about = $derived(sheetAbout('exercise-picker'));
	const swapFor = $derived(w.exercises.find((e) => e.exerciseId === (about ?? w.data.picking?.swap?.exerciseId)) ?? null);
	let typedQuery = $state<string | null>(null);
	const query = $derived(typedQuery ?? w.data.picking?.query ?? '');
	let foundNow = $state.raw<Found | null>(null);
	const found = $derived(foundNow ?? w.data.picking?.found ?? nothing);
	/** Only what needs none of the swapped exercise's gear: the rack is taken. */
	let otherGear = $state(untrack(() => w.data.picking?.otherGear ?? false));
	let searching = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;
	let request: AbortController | undefined;

	$effect(() => {
		if (!about) return;
		untrack(() => {
			typedQuery = '';
			foundNow = nothing;
			otherGear = false;
			void search();
		});
	});

	async function search() {
		clearTimeout(timer);
		request?.abort();
		const { signal } = (request = new AbortController());
		searching = true;
		const params = new URLSearchParams({ session: w.session.id });
		if (query.trim()) params.set('q', query.trim());
		if (swapFor) params.set('instead', swapFor.exerciseId);
		if (swapFor && otherGear) params.set('otherGear', '');
		let answer = nothing;
		try {
			const response = await fetch(`/train/workout/choices?${params}`, { signal });
			if (response.ok) answer = (await response.json()) as Found;
		} catch {
			// Offline, or a newer search took its place.
		}
		if (signal.aborted) return;
		foundNow = answer;
		searching = false;
	}
</script>

<Sheet id="exercise-picker" title={swapFor ? `Swap ${swapFor.name}` : 'Add exercise'} reopens={false}>
	<form
		method="GET"
		action="/train/workout#exercise-picker"
		onsubmit={(event) => {
			event.preventDefault();
			void search();
		}}
	>
		<input type="hidden" name="session" value={w.session.id} />
		<input type="hidden" name="picker" value={swapFor?.exerciseId ?? 'add'} />
		<label class="pc-search">
			<Search size={18} aria-hidden="true" />
			<span class="pc-sr">Search exercises</span>
			<input
				type="search"
				name="q"
				placeholder="Search"
				value={query}
				oninput={(event) => {
					typedQuery = event.currentTarget.value;
					clearTimeout(timer);
					timer = setTimeout(search, 220);
				}}
			/>
		</label>
		{#if swapFor}
			<label class="pc-chip gear">
				<input
					type="checkbox"
					name="otherGear"
					checked={otherGear}
					onchange={(event) => {
						otherGear = event.currentTarget.checked;
						void search();
					}}
				/>Other equipment
			</label>
		{/if}
	</form>
	<ul class="pc-card is-flush pc-list results" aria-busy={searching}>
		{#each found.items as choice (choice.id)}
			<li>
				<EditForm
					{w}
					op={swapFor ? 'swap' : 'add'}
					fields={swapFor ? { from: swapFor.exerciseId, to: choice.id } : { exerciseId: choice.id }}
					query="&picker={swapFor?.exerciseId ?? 'add'}&q={encodeURIComponent(query)}"
				>
					<button class="pc-row" disabled={w.busy}>
						<span class="pc-thumb is-sm"><Thumb url={choice.thumbnailUrl} size={16} /></span>
						<span class="pc-row__body">
							<span class="pc-row__title">{choice.name}</span>
							<span class="pc-row__sub">{choice.primaryAreas.map((a) => areaLabel[a] ?? a).join(', ')}</span>
						</span>
					</button>
				</EditForm>
			</li>
		{:else}
			<li class="pc-row pc-callout">{searching ? 'Searching…' : 'No exercises found.'}</li>
		{/each}
	</ul>
	{#if found.noGear && query.trim()}
		<p class="pc-section-note">{found.noGear} more {found.noGear === 1 ? 'needs' : 'need'} equipment {w.session.workout.locationName} doesn't have.</p>
	{/if}
</Sheet>

<style>
	.gear {
		margin-top: var(--space-3);
	}
	.results {
		max-height: 50dvh;
		margin-top: var(--space-3);
		overflow-y: auto;
	}
	.pc-row:disabled {
		opacity: 0.45;
		cursor: default;
	}
</style>
