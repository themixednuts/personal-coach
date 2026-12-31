<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { Workout } from './workout.svelte.js';

	/** One change to the workout's exercises, against the version on screen. */
	type Props = {
		w: Workout;
		op: 'swap' | 'add' | 'remove' | 'superset' | 'separate' | 'lowering';
		fields: Record<string, string | readonly string[]>;
		/** Where a refused change comes back to without JavaScript. */
		query?: string;
		children: Snippet;
	};
	let { w, op, fields, query = '', children }: Props = $props();
</script>

<form method="POST" action="?/edit&session={w.session.id}{query}" onsubmit={(event) => w.edit(event)}>
	<input type="hidden" name="workoutSessionId" value={w.session.id} />
	<input type="hidden" name="version" value={w.session.version} />
	<input type="hidden" name="op" value={op} />
	{#each Object.entries(fields) as [name, value] (name)}
		{#each [value].flat() as one (one)}<input type="hidden" {name} value={one} />{/each}
	{/each}
	{@render children()}
</form>
