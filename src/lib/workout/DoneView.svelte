<script lang="ts">
	import { X } from '@lucide/svelte';
	import { areaLabel } from '#lib/fitness/labels.js';
	import LoggedSets from '#lib/fitness/LoggedSets.svelte';
	import MuscleMap from '#lib/fitness/MuscleMap.svelte';
	import { fromLb } from '#lib/fitness/units.js';
	import { workoutWhen } from '#lib/fitness/when.js';
	import TakeRow from '#lib/supplements/TakeRow.svelte';
	import type { Session } from '#lib/server/plan.js';
	import { timer } from './live.js';
	import type { Workout } from './workout.svelte.js';

	/** A finished workout (StDone). `message` says why a change was refused, without JavaScript. */
	type Props = { w: Workout; summary: NonNullable<Session['summary']>; message: string | undefined };
	let { w, summary, message }: Props = $props();

	const finishedAt = $derived(w.session.finishedAt);
	const worked = $derived([
		...new Set(
			[...w.session.workout.exercises, ...w.data.takenOut]
				.filter((e) => w.setsOf(e.exerciseId).length)
				.flatMap((e) => e.primaryAreas)
		)
	]);
	const fmt = (n: number) => new Intl.NumberFormat('en-US').format(Math.round(n));
	const stats = $derived([
		{ label: 'Sets', value: String(summary.sets), unit: '' },
		...(summary.reps ? [{ label: 'Reps', value: fmt(summary.reps), unit: '' }] : []),
		...(summary.durationSec ? [{ label: 'Time held', value: timer(summary.durationSec), unit: '' }] : []),
		...(summary.volumeLb !== null ? [{ label: 'Volume', value: fmt(fromLb(summary.volumeLb, w.unit)), unit: w.unit }] : [])
	]);
</script>

<header class="pc-navbar done-bar">
	<a class="pc-iconbtn" href="/" aria-label="Close"><X size={22} aria-hidden="true" /></a>
	<span class="pc-navbar__title">Workout complete</span>
</header>
<section class="completed" aria-labelledby="done-h">
	{#if finishedAt}<p class="pc-caption center">{workoutWhen({ ...w.session, finishedAt })}</p>{/if}
	<h1 class="pc-title center" id="done-h">{w.session.workout.title}</h1>
	{#if worked.length}
		<div class="pc-card map">
			<MuscleMap primary={worked} label="Muscles worked" summary="Worked: {worked.map((a) => areaLabel[a] ?? a).join(', ')}." />
		</div>
	{/if}
	<dl class="pc-card pc-triad stats">
		{#each stats as { label, value, unit } (label)}
			<div><dt class="pc-stat__label">{label}</dt><dd class="pc-stat__value">{value}{#if unit}<small>{unit}</small>{/if}</dd></div>
		{/each}
	</dl>
	{#if w.data.shakes.length}
		<ul class="pc-card is-flush pc-list shakes" aria-label="Your shakes">
			{#each w.data.shakes as item (item.id)}<TakeRow {item} from={w.url} />{/each}
		</ul>
	{/if}
	{#if w.data.justNow}<a class="eat" href="/food/now">What can I eat now?</a>{/if}
	{#if message}<p class="pc-error" role="alert">{message}</p>{/if}
	<h2 class="pc-sr">Sets</h2>
	<div class="logged">
		<LoggedSets moves={w.moves.map((m) => ({ ...m, sets: w.setsOf(m.exerciseId) }))} unit={w.unit} edit={{ href: w.setHref, open: w.openLogged }} />
	</div>
	<div class="done-actions">
		<a class="pc-btn pc-btn--lg pc-btn--primary" href="/">Done</a>
		<form method="POST" action="?/reopen&session={w.session.id}" onsubmit={(event) => w.change(event, 'reopen')}>
			<input type="hidden" name="workoutSessionId" value={w.session.id} />
			<button class="pc-btn pc-btn--lg" disabled={w.busy}>Reopen workout</button>
		</form>
		<a class="pc-btn pc-btn--lg pc-btn--plain" href="/train/history">History</a>
		<form method="POST" action="?/remove&session={w.session.id}" onsubmit={(event) => w.change(event, 'remove')}>
			<input type="hidden" name="workoutSessionId" value={w.session.id} />
			<button class="pc-btn pc-btn--lg pc-btn--plain danger" disabled={w.busy}>Remove workout</button>
		</form>
	</div>
</section>

<style>
	.completed {
		width: 100%;
		max-width: 34rem;
		margin-inline: auto;
	}
	.done-bar {
		margin-inline: calc(var(--space-4) * -1);
	}
	.center {
		text-align: center;
	}
	.completed .pc-title {
		margin-top: 4px;
	}
	.map {
		margin-top: var(--space-4);
		padding: var(--space-5) var(--space-8);
	}
	.stats {
		margin-top: var(--space-3);
		padding: 0;
	}
	.stats dd {
		margin: 0;
	}
	.eat {
		display: block;
		width: fit-content;
		min-height: var(--tap);
		margin: var(--space-2) auto 0;
		align-content: center;
		color: var(--done);
		font-weight: 600;
		text-decoration: none;
	}
	.shakes,
	.pc-error,
	.logged {
		margin-top: var(--space-3);
	}
	.done-actions form {
		display: grid;
	}
	.done-actions {
		display: grid;
		gap: var(--space-2);
		margin-block: var(--space-6);
	}
	.danger {
		color: var(--danger);
	}
</style>
