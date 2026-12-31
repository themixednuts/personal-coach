<script lang="ts">
	import { Check, Dumbbell } from '@lucide/svelte';
	import { enhance, type SubmitFunction } from '$app/forms';
	import { goto } from '$app/navigation';
	import { clockTime, dayLabel, isoDay } from '#lib/dates.js';
	import { once } from '#lib/ui/action.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { liveWorkout } from './going.svelte.js';
	import { momentText, pauseReason, standAt, timer, type Clock } from './live.js';

	/**
	 * The workout that is open, where the next one stands otherwise: how far it is, how it stands,
	 * and the way back. One that was left offers its real end first.
	 */
	type Move = { id: string; name: string; thumbnailUrl: string | null; done: number; sets: number };
	type Open = Clock & { id: string; title: string; loggedAt: string | null; moves: readonly Move[] };
	/** `now`: the server's time, until the page's own clock runs. */
	let { open, now }: { open: Open; now: number } = $props();

	const live = liveWorkout();
	const same = $derived(live.workout?.id === open.id);
	const at = $derived(same ? live.now : now);
	const stand = $derived((same && live.stand) || standAt(open, at));
	const endedAt = $derived(stand.pause?.left ? ((same ? live.workout : open)?.live?.lastSetAt ?? null) : null);
	const href = $derived(`/train/workout?session=${open.id}`);

	/** The card already says its day. */
	const moment = (time: string) => (isoDay(time) === isoDay(open.startedAt) ? clockTime(time) : momentText(time, at));
	const day = $derived(isoDay(open.startedAt) === isoDay(at) ? 'Today' : dayLabel(open.startedAt));
	const state = $derived(open.loggedAt ? 'Open' : stand.pause ? 'Paused' : stand.rest ? 'Resting' : 'In progress');
	const done = $derived(open.moves.reduce((sum, move) => sum + Math.min(move.done, move.sets), 0));
	const sets = $derived(open.moves.reduce((sum, move) => sum + move.sets, 0));

	/** Both lead to the workout: finished, or going on. */
	const toWorkout: SubmitFunction =
		() =>
		async ({ result, update }) => {
			if (result.type === 'success') return goto(href, { invalidateAll: true });
			if (result.type !== 'failure') return update();
			showToast(String(result.data?.message ?? "Couldn't change the workout. Try again."));
		};
</script>

<section class="pc-card" aria-labelledby="open-h">
	<div class="pc-card__head">
		<div>
			<p class="pc-caption">{day}{open.loggedAt ? '' : ` · ${clockTime(open.startedAt)}`}</p>
			<h2 class="pc-title" id="open-h">{open.title}</h2>
		</div>
		<span class="pc-pill pc-pill--soon">{state}</span>
	</div>
	{#if stand.pause}
		<p class="pc-callout why">Paused at {moment(stand.pause.at)}. {pauseReason(stand.pause)}</p>
	{/if}
	<dl class="pc-stats">
		{#if !open.loggedAt}
			<div><dt class="pc-stat__label">Time</dt><dd class="pc-stat__value">{timer(stand.elapsed)}</dd></div>
		{/if}
		{#if stand.rest}
			<div><dt class="pc-stat__label">Rest</dt><dd class="pc-stat__value">{timer(stand.rest.passed)}</dd></div>
		{/if}
		<div><dt class="pc-stat__label">Moves</dt><dd class="pc-stat__value">{open.moves.length}</dd></div>
		<div><dt class="pc-stat__label">Sets done</dt><dd class="pc-stat__value">{done}<small>/ {sets}</small></dd></div>
	</dl>
	<div class="buttons">
		{#if endedAt}
			<form method="POST" action="/train/workout?/finish&session={open.id}" use:enhance={once(toWorkout)}>
				<input type="hidden" name="workoutSessionId" value={open.id} />
				<button class="pc-btn pc-btn--lg pc-btn--primary">Finish as of {moment(endedAt)}</button>
			</form>
		{/if}
		{#if stand.rest}
			<form method="POST" action="/train/workout?/clock&session={open.id}" use:enhance={once(toWorkout)}>
				<input type="hidden" name="workoutSessionId" value={open.id} />
				<input type="hidden" name="change" value="ready" />
				<button class="pc-btn pc-btn--lg pc-btn--primary">Ready</button>
			</form>
		{/if}
		{#if stand.pause}
			<form method="POST" action="/train/workout?/clock&session={open.id}" use:enhance={once(toWorkout)}>
				<input type="hidden" name="workoutSessionId" value={open.id} />
				<input type="hidden" name="change" value="goOn" />
				<button class="pc-btn pc-btn--lg" class:pc-btn--primary={!endedAt} class:is-soft={endedAt}>Resume workout</button>
			</form>
		{:else}
			<a class="pc-btn pc-btn--lg" class:pc-btn--primary={!stand.rest} class:is-soft={stand.rest} {href}>Resume workout</a>
		{/if}
	</div>
	<ol class="moves">
		{#each open.moves as move (move.id)}
			<li>
				<a href="{href}&ex={encodeURIComponent(move.id)}">
					<span class="pc-thumb">
						<Dumbbell size={18} aria-hidden="true" />
						{#if move.thumbnailUrl}<img src={move.thumbnailUrl} alt="" width="40" height="40" loading="lazy" onerror={(e) => e.currentTarget.remove()} />{/if}
					</span>
					<span class="name">{move.name}</span>
					<span class="pc-num count" class:is-done={move.done >= move.sets}
						>{#if move.done >= move.sets}<Check size={16} aria-hidden="true" />{/if}{move.done} / {move.sets}<span class="pc-sr"> sets done</span></span
					>
				</a>
			</li>
		{/each}
	</ol>
</section>

<style>
	.why {
		margin-top: var(--space-2);
	}
	.pc-stats {
		margin-top: var(--space-4);
	}
	.moves {
		margin: var(--space-3) 0 0;
		padding: 0;
		list-style: none;
	}
	.moves a {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 52px;
		color: inherit;
		text-decoration: none;
	}
	.pc-thumb {
		width: 40px;
		height: 40px;
	}
	.name {
		flex: 1;
		min-width: 0;
		font-size: 15px;
		line-height: 20px;
		font-weight: 600;
	}
	.count {
		display: inline-flex;
		flex: none;
		align-items: center;
		gap: var(--space-1);
		color: var(--ink-2);
		font-size: 14px;
		font-weight: 600;
	}
	.count.is-done {
		color: var(--done);
	}
	.buttons {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
		margin-top: var(--space-4);
	}
	.buttons :is(form, .pc-btn) {
		width: 100%;
	}
	.is-soft {
		background: var(--surface-2);
		box-shadow: none;
	}
</style>