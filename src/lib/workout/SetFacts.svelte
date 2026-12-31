<script lang="ts">
	import { noLoad, type Ex, type Row } from './rows.js';

	/** What a set's form says beside its numbers. Each field is there once for every set. */
	let { move, row, form }: { move: Ex; row: Row; form: string } = $props();
	const bare = $derived(noLoad(move, row));
	const facts = $derived({
		requestId: row.id,
		exerciseId: move.exerciseId,
		loggedBefore: String(move.rows.filter((r) => r.done).length),
		kind: row.kind,
		side: row.side ?? '',
		timed: String(move.timed),
		loadMode: row.mode ?? (bare ? '' : 'plain'),
		// It has no cell for a load.
		...(bare ? { load: '' } : {})
	});
</script>

{#each Object.entries(facts) as [name, value] (name)}<input type="hidden" {form} {name} {value} />{/each}
