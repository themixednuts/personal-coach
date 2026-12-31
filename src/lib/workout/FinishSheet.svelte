<script lang="ts">
	import Sheet from '#lib/ui/Sheet.svelte';
	import { momentText } from './live.js';
	import type { Workout } from './workout.svelte.js';

	/** Finish, or throw away a workout with nothing in it. */
	let { w }: { w: Workout } = $props();
	const count = $derived(w.setCount);
	/** A paused workout ended with its last set, not now. */
	const endedAt = $derived(w.running && w.stand.pause ? w.lastSetAt : null);
</script>

<Sheet id="finish-workout" title={count ? 'Finish workout' : 'End workout'}>
	{#if count}
		<p class="pc-callout">{count} {count === 1 ? 'set' : 'sets'} logged{w.toDo ? `, ${w.toDo} not done` : ''}.</p>
		<form method="POST" action="?/finish&session={w.session.id}" onsubmit={(event) => w.change(event, 'finish')}>
			<input type="hidden" name="workoutSessionId" value={w.session.id} />
			<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={w.busy}>{endedAt ? `Finish as of ${momentText(endedAt, w.now)}` : 'Finish workout'}</button>
		</form>
	{:else}
		<p class="pc-callout">No sets logged yet, so there is nothing to keep.</p>
	{/if}
	<form method="POST" action="?/remove&session={w.session.id}" onsubmit={(event) => w.change(event, 'remove')}>
		<input type="hidden" name="workoutSessionId" value={w.session.id} />
		<button class="pc-btn pc-btn--lg {count ? 'pc-btn--plain danger' : 'pc-btn--accent'}" disabled={w.busy}
			>{count ? `Remove workout and its ${count === 1 ? 'set' : 'sets'}` : 'Discard workout'}</button
		>
	</form>
</Sheet>

<style>
	.danger {
		color: var(--danger);
	}
</style>
