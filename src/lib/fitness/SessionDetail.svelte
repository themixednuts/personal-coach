<script lang="ts">
	import { dayTime } from '#lib/dates.js';
	import { fromLb } from '#lib/fitness/units.js';

	/** What a finished workout logged, set by set (History's detail). */
	type LoggedSet = { reps: number | null; durationSec: number | null; loadLb: number | null; rpe: number | null };
	type Props = {
		session: {
			title: string;
			startedAt: string;
			finishedAt: string;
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
	const dose = (s: LoggedSet) => {
		const amount = s.durationSec !== null ? `${s.durationSec} s` : s.reps !== null ? String(s.reps) : '?';
		const load = s.loadLb !== null ? ` × ${fromLb(s.loadLb, unit)} ${unit}` : s.durationSec === null ? ' reps' : '';
		return `${amount}${load}`;
	};
</script>

<div class="pc-head">
	<p class="pc-head__kicker">{dayTime(session.finishedAt)} · {minutes} min</p>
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
<ul class="pc-card is-flush pc-list">
	{#each session.logged as move (move.exerciseId)}
		<li class="move">
			<a class="pc-row__title" href="/train/exercises/{move.exerciseId}">{move.name}</a>
			<ol>
				{#each move.sets as set, i (i)}
					<li>
						<span class="pc-circle">{i + 1}</span>
						<span class="pc-num">{dose(set)}</span>
						{#if set.rpe !== null}<span class="pc-row__meta pc-num">RPE {set.rpe}</span>{/if}
					</li>
				{/each}
			</ol>
		</li>
	{/each}
</ul>

<style>
	.stats {
		padding: 0;
	}
	.stats dd {
		margin: 0;
	}
	.move {
		padding: var(--space-3) var(--space-4) var(--space-4);
	}
	a {
		text-decoration: none;
	}
	a:hover {
		text-decoration: underline;
	}
	ol {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
	li li {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		font-size: 15px;
		font-weight: 600;
	}
	li li .pc-row__meta {
		margin: 0 0 0 auto;
	}
</style>
