<script lang="ts">
	import { Check, Ellipsis, Plus } from '@lucide/svelte';
	import { targetText } from '#lib/fitness/aim.js';
	import { restLabel } from '#lib/fitness/labels.js';
	import { setLabels } from '#lib/fitness/sets.js';
	import AskWeight from './AskWeight.svelte';
	import MoveNotes from './MoveNotes.svelte';
	import { noLoad, roundsBefore, rowName, rowText, shortText, type Ex, type Row } from './rows.js';
	import SetCell from './SetCell.svelte';
	import SetFacts from './SetFacts.svelte';
	import Thumb from './Thumb.svelte';
	import WorkoutActions from './WorkoutActions.svelte';
	import type { Workout } from './workout.svelte.js';

	/**
	 * A superset, a round at a time: what to do first, what then, and the rest after it. One form
	 * logs the round; each set in it can also go alone.
	 */
	let { w, block }: { w: Workout; block: Ex[] } = $props();

	const form = 'round-form';
	const round = $derived(w.round);
	const turns = $derived(round?.turns.filter(({ rows }) => rows.length) ?? []);
	const before = $derived(roundsBefore(block, round));
	const rest = $derived(restLabel(Math.max(...block.map((move) => move.restSec))));
	const title = $derived(!round ? 'All rounds done' : round.warmup ? 'Warm-up first' : `Round ${round.number} of ${round.of}`);
	/** What to do, for someone who never did a superset. */
	const how = $derived.by(() => {
		if (!round) return '';
		if (round.warmup) return 'Then the first round.';
		const left = turns.filter(({ rows }) => rows.some((r) => !r.done));
		if (left.length === 1) return `Now ${left[0].move.name}, then rest ${rest}.`;
		return `Do ${left.length === 2 ? 'both' : `all ${left.length}`} in this order without a break, then rest ${rest}.`;
	});
	const nameOf = (move: Ex, row: Row) => `${move.name}, ${rowName(row, setLabels(move.rows)[move.rows.indexOf(row)]).toLowerCase()}`;
	function onsubmit(event: SubmitEvent) {
		event.preventDefault();
		const button = event.submitter as HTMLButtonElement | null;
		void w.log(button?.name === 'only' ? w.toLog.filter(({ row }) => row.id === button.value) : w.toLog);
	}
</script>

<section class="round" aria-labelledby="round-h">
	<div class="head">
		<p class="kicker">Superset</p>
		<h2 class="pc-title" id="round-h">{title}</h2>
		{#if how}<p class="pc-callout">{how}</p>{/if}
	</div>

	<form id={form} method="POST" action="?/log&session={w.session.id}" novalidate={w.mounted} {onsubmit}>
		<!-- What Enter in a cell presses. -->
		<button class="enter" tabindex="-1" aria-hidden="true">Log</button>
		<input type="hidden" name="workoutSessionId" value={w.session.id} />
		<input type="hidden" name="loadUnit" value={w.unit} />
	</form>

	{#if turns.length}
		<ol class="turns" data-sets>
			{#each turns as { move, rows }, i (move.exerciseId)}
				{@const done = rows.every((row) => row.done)}
				<li class="pc-card turn" class:is-done={done}>
					<div class="turn-head">
						<span class="pc-circle" class:is-done={done} class:is-cur={!done} aria-hidden="true">
							{#if done}<Check size={16} strokeWidth={3} />{:else}{i + 1}{/if}
						</span>
						<a class="picture" href="/train/exercises/{move.exerciseId}" aria-label="How to do {move.name}" onclick={(event) => w.openGuide(event, move)}>
							<Thumb url={move.guide?.thumbnailUrl} size={22} />
						</a>
						<div class="what">
							<h3>{move.name}</h3>
							<p class="pc-callout">{targetText(move.plan, move.guide?.equipment ?? [], w.unit)}</p>
						</div>
						<a
							class="pc-iconbtn"
							href="{w.url}&exercise={move.exerciseId}#exercise-actions"
							aria-label="{move.name} actions"
							data-about={move.exerciseId}><Ellipsis size={20} aria-hidden="true" /></a
						>
					</div>
					{#each rows as row (row.id)}
						{@const name = nameOf(move, row)}
						{#if row.done}
							<a class="logged" href={w.setHref(move.exerciseId, row.id)} aria-label="{name}: {rowText(move, row, w.unit)}, correct or remove" onclick={(event) => w.openRow(event, move, row)}>
								{#if row.side}<span class="side">{row.side}</span>{/if}<span class="pc-num">{shortText(move, row, w.unit)}</span><span class="pc-row__meta">Logged</span>
							</a>
						{:else}
							<SetFacts {move} {row} {form} />
							{#if row.side}<p class="side">{row.side} side</p>{/if}
							<div class="todo" data-row={row.id}>
							<div class="cells">
								<div class="cell">
									<small aria-hidden="true">{row.mode === 'assisted' ? 'Help' : 'Weight'}, {w.unit}</small>
									{#if noLoad(move, row)}
										<a class="pc-cell is-muted" href={w.setHref(move.exerciseId, 'new')} aria-label="Bodyweight, {name}: change the load" onclick={(event) => w.openRow(event, move, row)}>BW</a>
									{:else}
										<span class="input"><SetCell {w} {move} {row} field="load" {form} {name} /></span>
									{/if}
								</div>
								<div class="cell"><small aria-hidden="true">{move.timed ? 'Seconds' : 'Reps'}</small><SetCell {w} {move} {row} field="reps" {form} {name} /></div>
								<div class="cell"><small aria-hidden="true">RPE</small><SetCell {w} {move} {row} field="rpe" {form} {name} /></div>
								<button class="only" {form} name="only" value={row.id} formnovalidate disabled={row.saving} aria-label="Log only {name}">
									<span class="pc-tick"><Check size={16} strokeWidth={3} aria-hidden="true" /></span>
								</button>
							</div>
							<AskWeight {w} {move} {row} {form} />
							</div>
						{/if}
					{/each}
					{#if !done}<div class="notes"><MoveNotes {move} now={w.now} /></div>{/if}
				</li>
			{/each}
		</ol>
	{/if}

	{#if before.length}
		{#if round}<h3 class="pc-sh">Done</h3>{/if}
		<ol class="pc-card is-flush pc-list before">
			{#each before as moves, n (n)}
				<li>
					<span class="pc-circle is-done"><span class="pc-sr">Round</span>{n + 1}</span>
					<ul>
						{#each moves as { move, rows } (move.exerciseId)}
							{#each rows as row (row.id)}
								<li>
									<a href={w.setHref(move.exerciseId, row.id)} aria-label="{nameOf(move, row)}: {rowText(move, row, w.unit)}, correct or remove" onclick={(event) => w.openRow(event, move, row)}>
										<span class="name">{move.name}{row.side ? `, ${row.side}` : ''}</span>
										<span class="pc-num">{shortText(move, row, w.unit)}</span>
									</a>
								</li>
							{/each}
						{/each}
					</ul>
				</li>
			{/each}
		</ol>
	{/if}

	{#if w.mounted}
		<div class="pc-actions">
			<button type="button" class="pc-btn pc-btn--sm" onclick={() => w.addSet(block)}><Plus size={16} aria-hidden="true" />Add round</button>
		</div>
	{/if}
	<WorkoutActions {w} />
</section>

<style>
	.round {
		max-width: 40rem;
		margin-top: var(--space-4);
	}
	.kicker {
		margin: 0;
		color: var(--ink-2);
		font-size: 13px;
		font-weight: 700;
	}
	.head .pc-callout {
		margin-top: 2px;
	}
	.enter {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
	ol,
	ul {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.turns {
		display: grid;
		gap: var(--space-3);
		margin-top: var(--space-3);
	}
	.turn {
		display: grid;
		gap: var(--space-3);
		margin: 0;
		padding: var(--space-3);
	}
	.turn-head {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.picture {
		flex: none;
		width: 56px;
		height: 56px;
		overflow: hidden;
		border-radius: var(--radius-sm);
		background: var(--surface-3);
		color: var(--ink-3);
	}
	.what {
		flex: 1;
		min-width: 0;
	}
	.what h3 {
		font-size: 17px;
		line-height: 22px;
		font-weight: 700;
	}
	.turn.is-done .picture {
		opacity: 0.6;
	}
	.todo {
		display: grid;
		gap: var(--space-3);
	}
	.cells {
		display: grid;
		grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr) minmax(0, 1fr) 44px;
		gap: var(--space-2);
		align-items: end;
	}
	.cell {
		display: grid;
		gap: 4px;
		min-width: 0;
	}
	.cell small {
		color: var(--ink-3);
		font-size: 12px;
		font-weight: 600;
		text-align: center;
	}
	.input {
		position: relative;
	}
	a.pc-cell {
		text-decoration: none;
	}
	.cells :global(.pc-cell) {
		height: 44px;
		font-size: 18px;
	}
	.cells :global(.pc-cell.is-muted) {
		font-size: 14px;
	}
	.only {
		display: grid;
		place-items: center;
		width: 44px;
		height: 44px;
		border: 0;
		background: none;
		cursor: pointer;
	}
	.only:disabled {
		opacity: 0.5;
	}
	.side {
		margin: 0;
		color: var(--ink-2);
		font-size: 13px;
		font-weight: 700;
	}
	.side::first-letter {
		text-transform: capitalize;
	}
	.logged {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--tap);
		color: var(--ink);
		font-size: 16px;
		font-weight: 700;
		text-decoration: none;
	}
	.logged .pc-row__meta {
		margin-left: auto;
	}
	.notes:not(:has(*)) {
		display: none;
	}
	.notes > :global(:first-child) {
		margin-top: 0;
	}
	.before {
		margin-top: var(--space-3);
	}
	.before > li {
		display: flex;
		align-items: flex-start;
		gap: var(--space-3);
		padding: var(--space-2) var(--space-4);
	}
	.before .pc-circle {
		margin-top: 8px;
		font-size: 12px;
	}
	.before ul {
		flex: 1;
		min-width: 0;
	}
	.before a {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: var(--tap);
		color: var(--ink);
		font-size: 15px;
		font-weight: 600;
		text-decoration: none;
	}
	.before .name {
		min-width: 0;
	}
	.before .pc-num {
		flex: none;
	}
	@media not (min-width: 48rem) {
		:global(.entering) .notes,
		:global(.entering) .kicker {
			display: none;
		}
	}
</style>
