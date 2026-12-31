<script lang="ts">
	import { BookOpen, Check, Ellipsis, Plus } from '@lucide/svelte';
	import { targetText } from '#lib/fitness/aim.js';
	import { loadText, setLabels, workingSets, type SetNumbers } from '#lib/fitness/sets.js';
	import AskWeight from './AskWeight.svelte';
	import Demo from './Demo.svelte';
	import EditForm from './EditForm.svelte';
	import MoveNotes from './MoveNotes.svelte';
	import { noLoad, rowName, type Ex } from './rows.js';
	import SetCell from './SetCell.svelte';
	import SetFacts from './SetFacts.svelte';
	import WorkoutActions from './WorkoutActions.svelte';
	import type { Workout } from './workout.svelte.js';

	/** One move on its own (StSession): how it goes, and its sets in a table. */
	let { w, move }: { w: Workout; move: Ex } = $props();

	const next = $derived(move.rows.findIndex((r) => !r.done));
	const labels = $derived(setLabels(move.rows));
	const demo = $derived(!!move.guide?.media.length);
	const heading = $derived.by(() => {
		const row = move.rows[next];
		if (!row) return 'All sets logged';
		if (row.kind === 'warmup') return 'Warm-up';
		return `Set ${parseInt(labels[next], 10)} of ${workingSets(move.rows)}${row.side ? `, ${row.side} side` : ''}`;
	});
	const prevText = (set: SetNumbers | undefined) => {
		if (!set) return '—';
		const load = loadText(set, w.unit);
		const amount = set.durationSec !== null ? `${set.durationSec} s` : String(set.reps ?? '—');
		return load ? `${amount} × ${load}` : set.durationSec !== null ? amount : `${amount} reps`;
	};
</script>

<section class="move" aria-labelledby="move-h">
	<div class="move-head">
		<div>
			<h2 class="pc-title" id="move-h">{move.name}</h2>
			<p class="pc-callout">{heading} · target {targetText(move.plan, move.guide?.equipment ?? [], w.unit)}</p>
			<div class="notes"><MoveNotes {move} now={w.now} /></div>
		</div>
		<a
			class="pc-iconbtn is-filled"
			href="{w.url}&exercise={move.exerciseId}#exercise-actions"
			data-about={move.exerciseId}
			aria-label="{move.name} actions"><Ellipsis size={20} aria-hidden="true" /></a
		>
	</div>

	<div class="guide" class:bare={!demo}>
		{#if demo}
			<Demo guide={move.guide} name={move.name} />
			{#if w.entering}
				<button type="button" class="enlarge" onclick={w.closePad} aria-label="Hide keypad and show the demonstration"></button>
			{/if}
		{:else}
			<a class="pc-btn pc-btn--sm" href="/train/exercises/{move.exerciseId}" onclick={(event) => w.openGuide(event, move)}
				><BookOpen size={16} aria-hidden="true" />How to do it</a
			>
		{/if}
	</div>

	<div class="sets">
		<div class="pc-card table" data-sets>
			<div class="pc-settable" role="table" aria-label="Sets for {move.name}">
				<div class="row" role="row">
					<span class="pc-settable__h" role="columnheader">Set</span>
					<span class="pc-settable__h" role="columnheader">Last time</span>
					<span class="pc-settable__h" role="columnheader">Load</span>
					<span class="pc-settable__h" role="columnheader">{move.timed ? 'Secs' : 'Reps'}</span>
					<span class="pc-settable__h" role="columnheader">RPE</span>
					<span class="pc-settable__h" role="columnheader"><Check size={14} aria-label="Logged" /></span>
				</div>
				{#each move.rows as row, i (row.id)}
					{@const form = `set-${row.id}`}
					{@const name = rowName(row, labels[i])}
					{@const href = w.setHref(move.exerciseId, row.done ? row.id : 'new')}
					<div class="row" role="row" data-row={row.id}>
						<span role="cell"
							><a
								class="pc-circle"
								class:is-done={row.done}
								class:is-cur={i === next}
								class:warmup={row.kind === 'warmup'}
								{href}
								aria-label="{name}: {row.done ? 'correct or remove' : 'side, warm-up and more'}"
								onclick={(event) => w.openRow(event, move, row)}>{labels[i]}</a
							></span
						>
						<span role="cell" class="pc-setprev">{prevText(w.before(move, row))}</span>
						<span role="cell">
							{#if noLoad(move, row)}
								<a class="pc-cell is-muted" {href} aria-label="Bodyweight, {name}: change the load" onclick={(event) => w.openRow(event, move, row)}>BW</a>
							{:else}
								<SetCell {w} {move} {row} field="load" {form} {name} />
							{/if}
						</span>
						<span role="cell"><SetCell {w} {move} {row} field="reps" {form} {name} /></span>
						<span role="cell"><SetCell {w} {move} {row} field="rpe" {form} {name} /></span>
						<span role="cell">
							{#if row.done}
								<span class="pc-tick is-on" role="img" aria-label="{name} logged"><Check size={16} strokeWidth={3} aria-hidden="true" /></span>
							{:else}
								<form
									id={form}
									method="POST"
									action="?/log&session={w.session.id}"
									novalidate={w.mounted}
									onsubmit={(event) => {
										event.preventDefault();
										void w.log([{ move, row }]);
									}}
								>
									<input type="hidden" name="workoutSessionId" value={w.session.id} />
									<input type="hidden" name="loadUnit" value={w.unit} />
									<SetFacts {move} {row} {form} />
									<button class="pc-tick" disabled={row.saving} aria-label="Log {name.toLowerCase()}"><Check size={16} strokeWidth={3} aria-hidden="true" /></button>
								</form>
							{/if}
						</span>
						{#if i === next}<div class="asked" role="cell"><AskWeight {w} {move} {row} {form} /></div>{/if}
					</div>
				{/each}
			</div>
			<div class="pc-actions table-actions">
				<a
					class="pc-btn pc-btn--sm"
					href="{w.url}&ex={encodeURIComponent(move.exerciseId)}&extra={move.exerciseId}"
					onclick={(event) => {
						event.preventDefault();
						w.addSet([move]);
					}}><Plus size={16} aria-hidden="true" />Add set</a
				>
				{#if w.session.workout.canLower.includes(move.exerciseId) && move.plan.version !== 'lowering' && next >= 0}
					<EditForm {w} op="lowering" fields={{ exerciseId: move.exerciseId, on: 'true' }}>
						<button class="pc-btn pc-btn--sm" disabled={w.busy}>Only lower</button>
					</EditForm>
				{/if}
				{#if w.mounted}
					<button type="button" class="pc-btn pc-btn--sm" onclick={() => w.addWarmup(move)}><Plus size={16} aria-hidden="true" />Warm-up</button>
				{/if}
			</div>
		</div>
		<WorkoutActions {w} />
	</div>
</section>

<style>
	.move {
		margin-top: var(--space-4);
	}
	.move-head {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-1);
	}
	.move-head .pc-callout {
		margin-top: 2px;
	}
	.guide {
		position: relative;
		min-width: 0;
	}
	.guide :global(.pc-photos),
	.guide.bare {
		margin-block: var(--space-3);
	}
	.enlarge {
		position: absolute;
		inset: 0;
		border: 0;
		border-radius: var(--radius-md);
		background: none;
	}
	.table {
		margin-top: var(--space-4);
		padding: var(--space-3);
	}
	.pc-settable {
		grid-template-columns: 28px minmax(44px, 1fr) minmax(44px, 58px) repeat(2, minmax(40px, 46px)) 28px;
		row-gap: var(--space-2);
	}
	.row {
		display: grid;
		grid-column: 1 / -1;
		grid-template-columns: subgrid;
		align-items: center;
		row-gap: var(--space-2);
	}
	.row [role='cell'] {
		position: relative;
		min-width: 0;
	}
	.row [role='cell']:first-child {
		display: grid;
		place-items: center;
	}
	.row .asked {
		grid-column: 2 / -1;
	}
	.asked:not(:has(*)) {
		display: none;
	}
	.pc-tick:disabled {
		opacity: 0.5;
	}
	/* The set's number opens it; the tap area is a finger's. */
	a.pc-circle {
		position: relative;
		font-size: 12px;
		text-decoration: none;
	}
	a.pc-circle::after {
		content: '';
		position: absolute;
		inset: -8px;
	}
	.pc-circle.warmup:not(.is-done, .is-cur) {
		background: none;
		box-shadow: inset 0 0 0 1.5px var(--line);
	}
	a.pc-cell {
		text-decoration: none;
	}
	@media (pointer: coarse) {
		a.pc-cell {
			height: 44px;
		}
	}
	.table-actions {
		margin-top: var(--space-3);
	}
	/* Phones with the keypad up: the clip sits beside the name, so the sets fit above the pad. */
	@media not (min-width: 48rem) {
		:global(.entering) .move {
			display: grid;
			grid-template-columns: 96px minmax(0, 1fr);
			gap: 0 var(--space-3);
			margin-top: var(--space-3);
		}
		:global(.entering) .move:has(.bare) {
			grid-template-columns: minmax(0, 1fr);
		}
		:global(.entering) .move-head {
			grid-area: 1 / 2;
			align-self: center;
			margin: 0;
		}
		:global(.entering) .move:has(.bare) .move-head {
			grid-column: 1;
		}
		:global(.entering) .move-head :is(.pc-title, .pc-callout) {
			display: -webkit-box;
			overflow: hidden;
			-webkit-line-clamp: 2;
			line-clamp: 2;
			-webkit-box-orient: vertical;
		}
		:global(.entering) .move-head .pc-title {
			font-size: 18px;
			line-height: 22px;
		}
		:global(.entering) .notes,
		:global(.entering) .guide.bare,
		:global(.entering) .guide :global(:is(.chips, .cuenow, .pc-media__time, .failed, .slide, figcaption)) {
			display: none;
		}
		:global(.entering) .guide {
			grid-area: 1 / 1;
		}
		:global(.entering) .guide :global(:is(.pc-media, .pc-photos)) {
			margin: 0;
			border-radius: var(--radius-md);
		}
		:global(.entering) .sets {
			grid-column: 1 / -1;
		}
		:global(.entering) .table {
			margin-top: var(--space-3);
		}
	}
	/* Wide: the demonstration and its cues beside the sets. */
	@media (min-width: 48rem) {
		.move {
			display: grid;
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
			gap: 0 var(--space-6);
			align-items: start;
		}
		.move-head {
			grid-column: 1 / -1;
			margin-bottom: var(--space-3);
		}
		.table,
		.guide.bare {
			margin-top: 0;
		}
		.pc-settable {
			grid-template-columns: 28px minmax(56px, 1fr) minmax(44px, 72px) repeat(2, minmax(40px, 64px)) 28px;
		}
	}
	/* A phone on its side: the pad has the right half. */
	@media (min-width: 36rem) and (max-height: 32rem) {
		:global(.entering) .move {
			display: block;
		}
		:global(.entering) .guide {
			display: none;
		}
	}
</style>
