<script lang="ts">
	import { enhance } from '$app/forms';
	import { ChevronRight } from '@lucide/svelte';
	import { gearSummary } from '#lib/fitness/labels.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const places = $derived(
		[...data.plan.locations].sort((a, b) => Number(b.isDefault) - Number(a.isDefault))
	);
</script>

<svelte:head><title>Places & equipment · My plan</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Places & equipment" back={{ href: '/train/plan', label: 'My plan' }} />

	{#if data.removed}
		<form
			class="pc-card is-flush undo-row"
			method="POST"
			action="?/undo"
			role="status"
			use:enhance={() =>
				async ({ result, update }) => {
					if (result.type === 'failure') showToast(String(result.data?.message ?? "Couldn't restore the place. Try again."));
					await update();
				}}
		>
			<span>{data.removed.name} removed.</span>
			<button class="pc-btn pc-btn--sm">Undo</button>
		</form>
	{/if}

	{#if places.length}
		<ul class="pc-card is-flush pc-list">
			{#each places as place (place.id)}
				<li>
					<a class="pc-row" href="/train/plan/places/{encodeURIComponent(place.id)}">
						<span class="pc-row__body">
							<span class="pc-row__title">{place.name}</span>
							<span class="pc-row__sub">
								{place.isDefault ? `Default · ${gearSummary(place.equipment)}` : gearSummary(place.equipment)}
							</span>
						</span>
						<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
					</a>
				</li>
			{/each}
		</ul>
	{:else}
		<p class="pc-card is-flush empty">No places yet. Add one to get workouts.</p>
	{/if}

	<form
		class="add"
		method="POST"
		action="?/add"
		use:enhance={() =>
			async ({ result, update }) => {
				if (result.type === 'failure') showToast(String(result.data?.message ?? "Couldn't add the place. Try again."));
				await update();
			}}
	>
		<h2 class="pc-sh" id="add-h">Add a place</h2>
		<div class="choices" role="group" aria-labelledby="add-h">
			<button class="pc-chip" name="preset" value="commercialGym">Gym</button>
			<button class="pc-chip" name="preset" value="homeGym">Home gym</button>
			<button class="pc-chip" name="preset" value="bodyweight">Anywhere</button>
			<button class="pc-chip" name="preset" value="custom">Custom</button>
		</div>
		{#if form?.message}<p class="field-error" role="alert">{form.message}</p>{/if}
	</form>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.pc-row {
		min-height: 3.75rem;
	}
	.undo-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-3);
		padding: var(--space-2) var(--space-2) var(--space-2) var(--space-4);
	}
	.empty {
		padding: var(--space-4);
		color: var(--ink-2);
	}
	.add {
		margin-top: var(--space-6);
	}
	.choices {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.field-error {
		margin-top: var(--space-2);
		color: var(--danger);
		font-size: var(--fs-footnote);
	}
</style>
