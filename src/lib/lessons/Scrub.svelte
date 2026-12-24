<script lang="ts">
	/**
	 * The slider that drives a picture, from 0 to 1. With reduced motion it moves between `stops`
	 * instead of gliding, and so does the play button.
	 */
	import { Pause, Play } from '@lucide/svelte';
	import { onDestroy } from 'svelte';
	import { prefersReducedMotion } from 'svelte/motion';

	let {
		value = $bindable(),
		label,
		from,
		to,
		says,
		stops,
		seconds = 0,
		quiet = false
	}: {
		value: number;
		label: string;
		/** The words at each end. */
		from: string;
		to: string;
		/** What the picture shows now, for a screen reader. */
		says: string;
		stops: readonly number[];
		/** How long playing from end to end takes; 0 leaves the button out. */
		seconds?: number;
		/** The name is for screen readers only: what it moves is plain to see. */
		quiet?: boolean;
	} = $props();
	const uid = $props.id();

	const stepped = $derived(prefersReducedMotion.current);
	const nearest = $derived(stops.reduce((best, stop, i) => (Math.abs(stop - value) < Math.abs(stops[best] - value) ? i : best), 0));

	let frame = 0;
	let playing = $state(false);
	function stop() {
		playing = false;
		cancelAnimationFrame(frame);
	}
	onDestroy(() => {
		if (playing) stop();
	});
	function play() {
		if (playing) return stop();
		if (stepped) {
			value = stops[nearest === stops.length - 1 ? 0 : nearest + 1];
			return;
		}
		if (value >= 0.995) value = 0;
		playing = true;
		let last = performance.now();
		const tick = (now: number) => {
			value = Math.min(1, value + (now - last) / 1000 / seconds);
			last = now;
			if (value < 1) frame = requestAnimationFrame(tick);
			else playing = false;
		};
		frame = requestAnimationFrame(tick);
	}

	// A hundredth per arrow press is too fine to feel; a drag still gets it.
	function onkeydown(event: KeyboardEvent) {
		if (stepped) return;
		const by = { ArrowRight: 0.05, ArrowUp: 0.05, ArrowLeft: -0.05, ArrowDown: -0.05 }[event.key];
		if (!by) return;
		event.preventDefault();
		stop();
		value = Math.min(1, Math.max(0, Math.round((value + by) * 100) / 100));
	}
</script>

<div class="scrub">
	<label class={quiet ? 'pc-sr' : 'name'} for="{uid}-r">{label}</label>
	<div class="row">
		{#if seconds}
			<button type="button" class="pc-iconbtn is-filled" onclick={play} aria-label={playing ? 'Pause' : stepped ? `Next stage: ${label}` : `Play: ${label}`}>
				{#if playing}<Pause size={18} aria-hidden="true" />{:else}<Play size={18} aria-hidden="true" />{/if}
			</button>
		{/if}
		{#if stepped}
			<input
				id="{uid}-r"
				type="range"
				min="0"
				max={stops.length - 1}
				step="1"
				value={nearest}
				oninput={(event) => (value = stops[Number(event.currentTarget.value)])}
				aria-valuetext={says}
				style:--at="{(nearest / (stops.length - 1)) * 100}%"
			/>
		{:else}
			<input
				id="{uid}-r"
				type="range"
				min="0"
				max="1"
				step="0.01"
				{value}
				oninput={(event) => {
					stop();
					value = Number(event.currentTarget.value);
				}}
				{onkeydown}
				aria-valuetext={says}
				style:--at="{value * 100}%"
			/>
		{/if}
	</div>
	<div class="ends" class:indent={seconds} aria-hidden="true"><span>{from}</span><span>{to}</span></div>
</div>

<style>
	.scrub {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
	}
	.name {
		font-size: 14px;
		line-height: 20px;
		font-weight: 600;
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.ends {
		display: flex;
		justify-content: space-between;
		gap: var(--space-2);
		margin-top: -4px;
		font-size: 12px;
		line-height: 16px;
		font-weight: 500;
		color: var(--ink-3);
	}
	.ends.indent {
		padding-left: calc(var(--tap) + var(--space-3));
	}
	input {
		flex: 1;
		min-width: 0;
		width: 100%;
		height: var(--tap);
		margin: 0;
		appearance: none;
		background: none;
		cursor: grab;
		touch-action: pan-y;
	}
	input:active {
		cursor: grabbing;
	}
	input::-webkit-slider-runnable-track {
		height: 8px;
		border-radius: var(--radius-full);
		background: linear-gradient(to right, var(--ink) var(--at), var(--surface-3) var(--at));
	}
	input::-moz-range-track {
		height: 8px;
		border-radius: var(--radius-full);
		background: var(--surface-3);
	}
	input::-moz-range-progress {
		height: 8px;
		border-radius: var(--radius-full);
		background: var(--ink);
	}
	input::-webkit-slider-thumb {
		appearance: none;
		width: 28px;
		height: 28px;
		margin-top: -10px;
		border: 0;
		border-radius: 50%;
		background: #fff;
		box-shadow:
			0 0 0 1px rgba(0, 0, 0, 0.12),
			0 2px 6px rgba(0, 0, 0, 0.28);
	}
	input::-moz-range-thumb {
		width: 28px;
		height: 28px;
		border: 0;
		border-radius: 50%;
		background: #fff;
		box-shadow:
			0 0 0 1px rgba(0, 0, 0, 0.12),
			0 2px 6px rgba(0, 0, 0, 0.28);
	}
	input:focus-visible {
		outline: 2.5px solid var(--done);
		outline-offset: -2px;
		border-radius: var(--radius-md);
	}
</style>
