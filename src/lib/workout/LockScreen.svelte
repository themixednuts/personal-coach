<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { timerNote } from './lock-screen.js';
	import { checkNotify, choose, chosen, notify, OnScreen, type Choice } from './notify.svelte.js';
	import type { Workout } from './workout.svelte.js';

	/**
	 * What the lock screen shows of the workout: the live timer, notifications or nothing. Where a
	 * choice can't work yet, a tap on it says why. Last on the screen, because it only appears once
	 * the browser was asked.
	 */
	let { w }: { w: Workout } = $props();
	const screen = new OnScreen();
	const choices: [Choice, string][] = [
		['timer', 'Live timer'],
		['notifications', 'Notifications'],
		['off', 'Off']
	];

	/** Tapped, but it can't be turned on yet. */
	let wanted = $state<Choice | null>(null);
	const now = $derived(chosen());
	const note = $derived(notify.timer?.on ? timerNote(notify.timer) : null);

	function tap(choice: Choice) {
		const missing = choice === 'timer' ? !notify.timer : choice === 'notifications' && !!notify.why;
		wanted = missing ? choice : null;
		if (!missing) void choose(choice);
	}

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
	<section class="pc-card" aria-labelledby="lock-h">
		<h2 id="lock-h">On your lock screen</h2>
		<div class="pc-seg" role="group" aria-labelledby="lock-h" aria-busy={notify.busy}>
			{#each choices as [choice, name] (choice)}
				<button type="button" aria-pressed={now === choice} onclick={() => tap(choice)}>{name}</button>
			{/each}
		</div>
		<div class="about" aria-live="polite">
			{#if wanted === 'timer'}
				<p class="pc-callout">
					A timer that counts your rest on the lock screen needs the free app PushWard. It sees the names of your exercises
					and the times, never weights, reps or health data.
				</p>
				<a class="pc-btn" href="/more/devices#live-timer">Set it up</a>
			{:else if wanted === 'notifications'}
				<p class="pc-callout">{notify.why}</p>
			{:else if now === 'timer'}
				<p class="pc-callout">
					The time since your last set, and what comes next. It turns orange when the suggested rest is over, without a sound.
					It isn't updated while your PC is off or offline.
				</p>
				{#if note}<p class="pc-callout"><b>{note}</b></p>{/if}
				{#if notify.timer?.problem === 'refused'}<a class="pc-btn" href="/more/devices#live-timer">Connect it again</a>{/if}
			{:else if now === 'notifications'}
				<p class="pc-callout">
					One when the suggested rest is over, and one if the workout pauses by itself. None come while your PC is off or
					offline.
				</p>
			{:else}
				<p class="pc-callout">A live timer counts your rest there. Notifications tell you when it is over.</p>
			{/if}
		</div>
		<p class="pc-error" role="alert" hidden={!notify.problem}>{notify.problem}</p>
	</section>
{/if}

<style>
	.pc-card,
	.about {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.pc-card {
		margin-top: var(--space-4);
	}
	h2 {
		font-size: 15px;
		line-height: 20px;
		font-weight: 600;
	}
	.pc-callout {
		margin: 0;
	}
	.pc-btn {
		justify-self: start;
	}
	[aria-busy='true'] {
		opacity: 0.5;
	}
	@media (max-width: 22rem) {
		.pc-seg > button {
			padding-inline: var(--space-1);
			font-size: 13px;
		}
	}
</style>
