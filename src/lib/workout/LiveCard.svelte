<script lang="ts">
	import { goto } from '$app/navigation';
	import { PictureInPicture2 } from '@lucide/svelte';
	import { dayLabel } from '#lib/dates.js';
	import { restLabel } from '#lib/fitness/labels.js';
	import { sendOnce } from '#lib/ui/action.js';
	import type { LiveWorkout } from './going.svelte.js';
	import { momentText, nextText, timer } from './live.js';

	/**
	 * The workout in progress on one line: what comes next, its rest or its time, and the button for
	 * it. A tap goes back to the workout. `pinned`: it is the whole of the small window on top.
	 */
	let { live, pinned = false }: { live: LiveWorkout; pinned?: boolean } = $props();
	const workout = $derived(live.workout);
	const stand = $derived(live.stand);
	const href = $derived(`/train/workout?session=${workout?.id}`);

	const next = $derived(workout?.live?.next ?? null);
	/** One logged for an earlier day goes on nowhere: it has no clock and no next set to name. */
	const later = $derived(!!workout && !workout.live);
	const what = $derived(later ? workout!.title : [nextText(next), next?.superset ? next.names.join(' + ') : ''].filter(Boolean).join(' · '));
	const over = $derived(!!stand?.rest && stand.rest.passed >= stand.rest.seconds);
	const how = $derived.by(() => {
		if (!stand || !workout) return '';
		if (later) return `For ${dayLabel(workout.startedAt)}, not finished yet`;
		if (stand.pause) return `Paused at ${momentText(stand.pause.at, live.now)}`;
		if (stand.rest) return over ? `Past the suggested ${restLabel(stand.rest.seconds)}` : `Rest about ${restLabel(stand.rest.seconds)}`;
		return workout.title;
	});
	/** One left long ago may be over: the workout itself asks which. */
	const button = $derived(
		stand?.rest
			? ({ change: 'ready', label: 'Ready' } as const)
			: stand?.pause && !stand.pause.left
				? ({ change: 'goOn', label: 'Go on' } as const)
				: null
	);

	/** From the small window the app's own window comes forward. */
	function open(event: MouseEvent) {
		if (!pinned) return;
		event.preventDefault();
		window.focus();
		void goto(href);
	}
</script>

{#if workout && stand}
	<section class="live" class:pinned class:over aria-label="Workout in progress">
		<a {href} onclick={open}>
			{#if !later}<span class="time pc-num" class:still={stand.pause}
				><span class="pc-sr">{stand.rest ? 'Rest' : 'Elapsed'}</span> {timer(stand.rest ? stand.rest.passed : stand.elapsed)}</span
			>{/if}
			<span class="text"><b>{what}</b><small>{how}</small></span>
		</a>
		{#if button}
			<form method="POST" action="/train/workout?/clock&session={workout.id}" onsubmit={(event) => sendOnce(event, () => live.change(button.change))}>
				<input type="hidden" name="workoutSessionId" value={workout.id} />
				<input type="hidden" name="change" value={button.change} />
				<button class="do">{button.label}</button>
			</form>
		{/if}
		{#if live.canPin && !later && !pinned && !live.pinned}
			<button class="pin" type="button" aria-label="Keep on top" title="Keep on top of other windows" onclick={() => live.pin()}
				><PictureInPicture2 size={18} aria-hidden="true" /></button
			>
		{/if}
	</section>
{/if}

<style>
	.live {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
		min-height: 60px;
		padding: 6px 8px 6px 4px;
		border-radius: var(--radius-md);
		background: var(--ink);
		color: var(--surface);
	}
	a {
		display: flex;
		flex: 1;
		align-items: center;
		gap: var(--space-3);
		min-width: 0;
		min-height: var(--tap);
		padding-left: var(--space-3);
		border-radius: var(--radius-sm);
		color: inherit;
		text-decoration: none;
	}
	.time {
		flex: none;
		font-size: 22px;
		line-height: 28px;
		font-weight: 700;
	}
	.still {
		opacity: 0.7;
	}
	.text {
		display: grid;
		min-width: 0;
	}
	b,
	small {
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	b {
		font-size: 15px;
		line-height: 20px;
		font-weight: 600;
	}
	small {
		font-size: 13px;
		line-height: 18px;
		opacity: 0.8;
	}
	form {
		display: contents;
	}
	button {
		flex: none;
		height: var(--tap);
		border: 0;
		border-radius: var(--radius-full);
		font: inherit;
		font-weight: 700;
		cursor: pointer;
	}
	.do {
		padding: 0 var(--space-5);
		background: var(--surface);
		color: var(--ink);
		font-size: 15px;
	}
	.pin {
		display: grid;
		place-items: center;
		width: var(--tap);
		background: transparent;
		color: inherit;
	}
	:is(a, button):focus-visible {
		outline: 2px solid var(--surface);
		outline-offset: -4px;
	}
	.do:focus-visible {
		outline-color: var(--ink);
	}
	/* In the narrow side bar the buttons get a row of their own. */
	@container (max-width: 17rem) {
		.live:has(.do) {
			flex-wrap: wrap;
			padding: 6px 8px 8px;
		}
		.live:has(.do) a {
			flex-basis: 100%;
			padding-left: var(--space-2);
		}
		.do {
			flex: 1;
		}
	}
	/* The whole small window. */
	.pinned {
		position: fixed;
		inset: 0;
		border-radius: 0;
		padding: var(--space-3) var(--space-4) var(--space-3) var(--space-1);
	}
	.pinned .time {
		font-size: 32px;
		line-height: 36px;
	}
	@media (forced-colors: active) {
		.live,
		.do {
			border: 1px solid;
		}
	}
</style>