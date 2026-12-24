<script lang="ts">
	import { cuisines, maxCuisines } from '#lib/cuisines.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const saved = $derived(form?.input?.cuisinePreferences ?? data.profile.goal.cuisinePreferences);

	// Live count while tapping. With JS, at the limit the rest wait until one is cleared; without
	// JS nothing is disabled (a swap is one save) and the API's limit message is shown instead.
	let picked = $state<string[] | null>(null);
	const chosen = $derived(picked ?? [...saved]);
	let hydrated = $state(false);
	$effect(() => {
		hydrated = true;
	});
	const full = $derived(hydrated && chosen.length >= maxCuisines);

	function toggle(event: Event) {
		const input = event.currentTarget as HTMLInputElement;
		picked = input.checked ? [...chosen, input.value] : chosen.filter((id) => id !== input.value);
	}
</script>

<svelte:head><title>Cuisines · Goals</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Cuisines" back={{ href: '/goals', label: 'Goals' }} />
	<SettingsForm failure="Couldn't save goals. Try again." version={data.profile.version} message={form?.message}>
		<div class="head">
			<p class="helper">Ranks these a little higher in suggestions. Every cuisine stays in.</p>
			<p class="count pc-num" aria-live="polite">{chosen.length} of {maxCuisines}</p>
		</div>
		<div class="grid" role="group" aria-label="Cuisines, up to {maxCuisines}">
			{#each cuisines as cuisine (cuisine.id)}
				{@const on = chosen.includes(cuisine.id)}
				<label class="pc-chip" class:muted={full && !on}>
					<input
						type="checkbox"
						name="cuisine"
						value={cuisine.id}
						defaultChecked={saved.includes(cuisine.id)}
						disabled={full && !on}
						onchange={toggle}
					/>
					{cuisine.label}
				</label>
			{/each}
		</div>
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.head {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.head .helper {
		margin: 0;
	}
	.count {
		flex: none;
		color: var(--ink-3);
		font-size: var(--fs-footnote);
		font-weight: var(--weight-bold);
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(8.5rem, 1fr));
		gap: var(--space-2);
	}
	.grid .pc-chip {
		justify-content: center;
		min-height: 3rem;
		white-space: normal;
		text-align: center;
	}
	.pc-chip.muted {
		opacity: 0.45;
		cursor: not-allowed;
	}
</style>
