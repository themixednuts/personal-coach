<script lang="ts">
	import { enhance } from '$app/forms';
	import type { EatenBefore } from '#lib/server/nutrition.js';
	import { loggingAgain, portionText, shortFacts } from './log.js';

	/** A food from the diary: one tap logs it as it was the last time (StFoodSheet's row). */
	let {
		food,
		day,
		numbers = false,
		logged
	}: {
		food: EatenBefore;
		/** The diary day, when that isn't today. */
		day?: string;
		/** Its calories and protein too. */
		numbers?: boolean;
		logged?: () => void;
	} = $props();
	const about = $derived([portionText(food.portion), numbers && shortFacts(food)].filter(Boolean).join(' · '));
	const fields = $derived({
		name: food.name,
		portion: food.portion,
		source: food.source,
		calories: food.calories,
		proteinG: food.proteinG,
		carbsG: food.carbsG,
		fatG: food.fatG
	});
</script>

<li class="pc-row">
	<span class="pc-row__body">
		<span class="pc-row__title">{food.name}</span>
		{#if about}<span class="pc-row__sub">{about}</span>{/if}
	</span>
	<form method="POST" action={day ? `/food?/log&day=${day}` : '/food?/log'} use:enhance={loggingAgain(food.name, logged)}>
		{#each Object.entries(fields) as [name, value] (name)}<input type="hidden" {name} value={value ?? ''} />{/each}
		<input type="hidden" name="requestId" value={crypto.randomUUID()} />
		<button class="pc-btn" aria-label="Log {food.name}">Log</button>
	</form>
</li>
