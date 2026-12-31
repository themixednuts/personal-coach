<script lang="ts">
	import { Pause, PictureInPicture2, X } from '@lucide/svelte';
	import CueToggle from '#lib/cues/CueToggle.svelte';
	import { dayLabel } from '#lib/dates.js';
	import ClockForm from './ClockForm.svelte';
	import { liveWorkout } from './going.svelte.js';
	import { timer } from './live.js';
	import type { Workout } from './workout.svelte.js';

	/** The time of the workout and where in it you are. Always at the top. */
	let { w }: { w: Workout } = $props();
	const live = liveWorkout();
	const time = $derived(timer(w.stand.elapsed));
</script>

<header class="pc-sesbar">
	<a class="pc-iconbtn" href="/train" aria-label="Minimize workout"><X size={22} aria-hidden="true" /></a>
	<div class="title">
		{#if w.session.loggedAt}
			<span class="pc-sesbar__clock">{dayLabel(w.session.startedAt)}</span>
		{:else}
			<span class="pc-sesbar__clock" class:paused={w.stand.pause}
				><span class="pc-sr">{w.stand.pause ? 'Paused at' : 'Elapsed'}</span> {time}</span
			>
		{/if}
		<h1 class="pc-row__meta">{w.session.workout.title}{w.blocks.length ? ` · ${w.focus + 1} of ${w.blocks.length}` : ''}</h1>
	</div>
	<CueToggle />
	{#if w.running && live.canPin}
		<button class="pc-iconbtn is-filled" type="button" aria-pressed={live.pinned} aria-label="Keep on top" title="Keep on top of other windows" onclick={() => live.pin()}
			><PictureInPicture2 size={20} aria-hidden="true" /></button
		>
	{/if}
	{#if w.running && !w.stand.pause}
		<ClockForm {w} change="pause">
			<button class="pc-iconbtn is-filled" aria-label="Pause workout"><Pause size={20} aria-hidden="true" /></button>
		</ClockForm>
	{/if}
</header>

<style>
	.pc-sesbar {
		margin-inline: calc(var(--space-4) * -1);
		background: var(--bg);
	}
	.title {
		flex: 1;
		min-width: 0;
	}
	h1 {
		margin: 0;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.paused {
		color: var(--ink-3);
	}
	@media (min-width: 48rem) {
		.pc-sesbar {
			margin-inline: calc(var(--space-8) * -1);
			padding-inline: calc(var(--space-8) - 11px) var(--space-8);
		}
	}
</style>
