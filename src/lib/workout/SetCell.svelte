<script lang="ts">
	import { loadUnitName } from '#lib/fitness/units.js';
	import type { Ex, Row } from './rows.js';
	import type { Field, Workout } from './workout.svelte.js';

	/** One number of a set. Touch types with the keypad, a mouse and keyboard in the cell. */
	type Props = { w: Workout; move: Ex; row: Row; field: Field; form: string; name: string };
	let { w, move, row, field, form, name }: Props = $props();

	const mode = $derived(field === 'load' ? row.mode : null);
	const step = $derived(field === 'load' && row.kind === 'work' && !row.done ? move.plan.aim?.step : null);
	const label = $derived.by(() => {
		if (field === 'rpe') return 'RPE';
		if (field === 'reps') return move.timed ? 'Seconds' : 'Reps';
		return `${mode === 'added' ? 'Added load' : mode === 'assisted' ? 'Help' : 'Load'} in ${loadUnitName(w.unit)}`;
	});
	const note = $derived(field !== 'rpe' || row.rpe ? '' : row.done ? ', not recorded' : ', optional');
</script>

{#if mode}<span class="sign" aria-hidden="true">{mode === 'added' ? '+' : '−'}</span>{/if}
<input
	id="{field}-{row.id}"
	class="pc-cell"
	class:signed={mode}
	class:is-active={w.entering && w.target?.row.id === row.id && w.target.field === field}
	{form}
	name={field === 'reps' ? 'amount' : field}
	inputmode={w.mounted ? 'none' : field === 'reps' ? 'numeric' : 'decimal'}
	placeholder={step === 'up' ? '↑' : step === 'down' ? '↓' : '—'}
	required={field === 'reps' || (field === 'load' && move.weighted)}
	autocomplete="off"
	aria-label="{label}, {name}{note}"
	bind:value={() => row[field], (value) => w.type(row, field, value)}
	readonly={row.done}
	onfocus={(event) => w.enter(event.currentTarget, row, field)}
	onclick={(event) => (row.done ? w.openRow(event, move, row) : !w.entering && w.enter(event.currentTarget, row, field))}
/>

<style>
	.sign {
		position: absolute;
		inset: 0 auto 0 7px;
		display: grid;
		place-items: center;
		color: var(--ink-2);
		font-weight: 700;
		pointer-events: none;
	}
	.signed {
		padding-left: 14px;
	}
	.pc-cell[readonly] {
		cursor: pointer;
	}
	@media (pointer: coarse) {
		.pc-cell {
			height: 44px;
		}
	}
</style>
