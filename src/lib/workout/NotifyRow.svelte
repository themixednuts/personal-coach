<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { checkNotify, notify, OnScreen, switchNotify } from './notify.svelte.js';
	import type { Workout } from './workout.svelte.js';

	/**
	 * The one switch for notifications about the workout. Where they can't work it says why instead.
	 * Last on the screen, because it only appears once the browser was asked.
	 */
	let { w }: { w: Workout } = $props();
	const screen = new OnScreen();

	onMount(() => {
		void checkNotify().then(screen.changed);
		return () => screen.left();
	});
	$effect(() => {
		const { live, now } = w;
		untrack(() => screen.tick(live, now));
	});
</script>

<svelte:document onvisibilitychange={screen.changed} />
<svelte:window onpagehide={screen.left} />

{#if notify.ready}
	<div class="pc-card">
		{#if notify.why}
			<b>Workout notifications</b>
			<p class="pc-callout">{notify.why}</p>
		{:else}
			<label>
				<b>Workout notifications</b>
				<input
					class="pc-switch"
					type="checkbox"
					role="switch"
					aria-describedby="notify-about"
					bind:checked={() => !!notify.id, (on) => void switchNotify(on)}
					aria-busy={notify.busy}
				/>
			</label>
			<p class="pc-callout" id="notify-about">
				One when the suggested rest is over, and one if the workout pauses by itself. They are ordinary notifications, not a
				running timer. None come while your PC is off or offline.
			</p>
		{/if}
		<p class="pc-error" role="alert" hidden={!notify.problem}>{notify.problem}</p>
	</div>
{/if}

<style>
	.pc-card {
		margin-top: var(--space-4);
	}
	label {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: var(--tap);
		margin-top: calc(var(--space-2) * -1);
		cursor: pointer;
	}
	b {
		font-size: 15px;
		line-height: 20px;
		font-weight: 600;
	}
	.pc-callout {
		margin: 0;
	}
	[aria-busy='true'] {
		opacity: 0.5;
	}
</style>
