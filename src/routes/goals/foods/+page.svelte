<script lang="ts">
	import { cuisines, maxCuisines } from '#lib/cuisines.js';
	import { foodGroups, isGroup } from '#lib/foods-avoided.js';
	import { enhance } from '$app/forms';
	import { once } from '#lib/ui/action.js';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import type { PageProps } from './$types.js';

	/** What Cook leaves out, and what it ranks a little higher. */
	let { data, form }: PageProps = $props();
	const goal = $derived(form?.input ?? data.profile.goal);
	const saved = $derived(goal.cuisinePreferences);
	const other = $derived(goal.avoidFoods.filter((food) => !isGroup(food)).join(', '));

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

<svelte:head><title>Foods · Goals</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Foods" back={{ href: '/goals', label: 'Goals' }} />
	<SettingsForm failure="Couldn't save goals. Try again." version={data.profile.version} message={form?.message}>
		<section aria-labelledby="avoid-h">
			<h2 class="pc-sh" id="avoid-h">Leave out</h2>
			<div class="pc-chips" role="group" aria-labelledby="avoid-h">
				{#each foodGroups as group (group.id)}
					<label class="pc-chip"
						><input type="checkbox" name="avoid" value={group.id} defaultChecked={goal.avoidFoods.includes(group.id)} />{group.label}</label
					>
				{/each}
			</div>
			<label class="pc-field other">
				<span>Others</span>
				<input name="avoidOther" autocomplete="off" placeholder="Cilantro, olives" defaultValue={other} />
			</label>
			<p class="pc-section-note">
				Suggestions skip recipes that name these. It goes by the ingredient list, so with an allergy, check the recipe and the label yourself.
			</p>
		</section>

		<section aria-labelledby="eaters-h">
			<h2 class="pc-sh" id="eaters-h">Dinner</h2>
			<label class="pc-field">
				<span>How many eat</span>
				<input class="pc-num" name="eaters" type="number" inputmode="numeric" min="1" max="12" autocomplete="off" placeholder="1" defaultValue={goal.eaters ?? ''} />
			</label>
			<p class="pc-section-note">Dinners and the shopping list are made for this many. Until you say, that is one.</p>
		</section>

		<section aria-labelledby="cuisines-h">
			<div class="pc-sh">
				<h2 class="pc-sh__title" id="cuisines-h">Favorite cuisines</h2>
				<span class="pc-sh__meta pc-num" aria-live="polite">{chosen.length} of {maxCuisines}</span>
			</div>
			<div class="pc-chips" role="group" aria-label="Cuisines, up to {maxCuisines}">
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
			<p class="pc-section-note">These rank a little higher. Every cuisine stays in.</p>
		</section>
	</SettingsForm>
	{#if data.refused?.length}
		<section aria-labelledby="refused-h">
			<h2 class="pc-sh" id="refused-h">Dishes never to suggest</h2>
			<ul class="pc-card is-flush pc-list">
				{#each data.refused as dish (dish.dishId)}
					<li class="pc-row">
						<span class="pc-row__body"><span class="pc-row__title">{dish.name}</span></span>
						<form method="POST" action="?/allow" use:enhance={once()}>
							<button class="pc-btn pc-btn--sm" name="dishId" value={dish.dishId} aria-label="Suggest {dish.name} again">Suggest again</button>
						</form>
					</li>
				{/each}
			</ul>
		</section>
	{/if}
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.other {
		margin-top: var(--space-3);
	}
	.pc-chip.muted {
		opacity: 0.45;
		cursor: not-allowed;
	}
</style>
