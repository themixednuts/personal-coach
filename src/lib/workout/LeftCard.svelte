<script lang="ts">
	import { enhance } from '$app/forms';
	import { toWorkout } from './back.js';
	import { momentText } from './live.js';

	/**
	 * A workout that was left, on Today: its real end first, as on its own pause card, or going on.
	 * `top`: nothing comes before it today.
	 */
	let {
		workout,
		endedAt,
		now,
		top
	}: { workout: { id: string; title: string; sets: number }; endedAt: string; now: number; top: boolean } = $props();
	const saved = $derived(
		workout.sets ? `${workout.sets} ${workout.sets === 1 ? 'set' : 'sets'} saved` : 'only warm-up sets saved'
	);
</script>

<section class={top ? 'pc-hero' : 'pc-card under'} aria-labelledby="left-h">
	<p class="pc-caption">{top ? 'Next · Train' : 'Train'}</p>
	<h2 class={top ? 'pc-hero__title' : 'pc-title'} id="left-h">{workout.title}</h2>
	<p class={top ? 'pc-hero__sub' : 'pc-callout'}>Still open, with {saved}.</p>
	<div class="pc-actions">
		<form method="POST" action="/train/workout?/finish&session={workout.id}" use:enhance={toWorkout(workout.id)}>
			<input type="hidden" name="workoutSessionId" value={workout.id} />
			<button class="pc-btn pc-btn--sm" class:pc-btn--primary={!top}>Finish as of {momentText(endedAt, now)}</button>
		</form>
		<form method="POST" action="/train/workout?/clock&session={workout.id}" use:enhance={toWorkout(workout.id)}>
			<input type="hidden" name="workoutSessionId" value={workout.id} />
			<input type="hidden" name="change" value="goOn" />
			<button class="pc-btn pc-btn--sm" class:pc-btn--ghost={top}>Resume</button>
		</form>
	</div>
</section>

<style>
	.under {
		margin-top: var(--space-3);
	}
	.under .pc-actions {
		margin-top: var(--space-3);
	}
</style>
