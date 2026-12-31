<script lang="ts">
	import { missing, type Ex, type Row } from './rows.js';
	import type { Workout } from './workout.svelte.js';

	/** Asked right under a set that says nothing without its weight. */
	let { w, move, row, form }: { w: Workout; move: Ex; row: Row; form: string } = $props();
</script>

{#if !row.done && missing(move, row) === 'load'}
	<p class="ask">
		<label for="load-{row.id}">What weight?</label>
		<button
			class="pc-btn pc-btn--sm"
			{form}
			name="noWeight"
			value={row.id}
			formnovalidate
			onclick={(event) => {
				event.preventDefault();
				w.type(row, 'load', '0');
			}}>No weight</button
		>
	</p>
{/if}

<style>
	.ask {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin: 0;
	}
	label {
		font-size: 14px;
		font-weight: 700;
	}
</style>
