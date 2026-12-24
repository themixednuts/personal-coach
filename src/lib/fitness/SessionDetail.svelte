<script lang="ts">
	import { clockTime, dayTime } from '#lib/dates.js';
	import LoggedSets from './LoggedSets.svelte';
	import type { SetNumbers } from './sets.js';
	import { fromLb } from './units.js';
	import { clockIn } from './when.js';

	/** What a finished workout logged, set by set (History's detail). */
	type LoggedSet = SetNumbers & { id: string; rpe: number | null };
	type Props = {
		session: {
			id: string;
			title: string;
			startedAt: string;
			finishedAt: string;
			zone?: string | undefined;
			sets: number;
			reps: number;
			volumeLb: number | null;
			logged: readonly { exerciseId: string; name: string; sets: readonly LoggedSet[] }[];
		};
		unit: 'lb' | 'kg';
	};
	let { session, unit }: Props = $props();
	const fmt = (n: number) => new Intl.NumberFormat('en-US').format(Math.round(n));
	const minutes = $derived(Math.max(1, Math.round((Date.parse(session.finishedAt) - Date.parse(session.startedAt)) / 60000)));
</script>

<div class="pc-head">
	<p class="pc-head__kicker">{dayTime(clockIn(session.startedAt, session.zone))}–{clockTime(clockIn(session.finishedAt, session.zone))} · {minutes} min</p>
	<h2 class="pc-title">{session.title}</h2>
</div>
<dl class="pc-card pc-triad stats">
	<div><dt class="pc-stat__label">Sets</dt><dd class="pc-stat__value">{session.sets}</dd></div>
	<div><dt class="pc-stat__label">Reps</dt><dd class="pc-stat__value">{fmt(session.reps)}</dd></div>
	<div>
		<dt class="pc-stat__label">Volume</dt>
		<dd class="pc-stat__value" class:is-unknown={session.volumeLb === null}>
			{#if session.volumeLb === null}Unknown{:else}{fmt(fromLb(session.volumeLb, unit))}<small>{unit}</small>{/if}
		</dd>
	</div>
</dl>
<LoggedSets moves={session.logged} {unit} />
<a class="pc-btn edit" href="/train/workout?session={session.id}">Edit workout</a>

<style>
	.stats {
		padding: 0;
	}
	.stats dd {
		margin: 0;
	}
	.edit {
		margin-top: var(--space-3);
	}
</style>
