<script lang="ts">
	import Thumb from './Thumb.svelte';
	import type { Workout } from './workout.svelte.js';

	/** Everything in the workout, in order. A superset is one item with its moves' pictures. */
	let { w }: { w: Workout } = $props();
</script>

<nav class="pc-thumbs strip" aria-label="Moves">
	{#each w.blocks as block, i (block[0].exerciseId)}
		{@const done = block.every((move) => move.rows.every((row) => row.done))}
		<a
			href="{w.url}&ex={encodeURIComponent(block[0].exerciseId)}"
			class:is-done={done}
			style:--moves={block.length}
			aria-current={i === w.focus ? 'step' : undefined}
			aria-label="{block.length > 1 ? 'Superset: ' : ''}{block.map((move) => move.name).join(' and ')}{done ? ', done' : ''}"
			data-sveltekit-replacestate
			data-sveltekit-noscroll
			onclick={(event) => w.pick(event, i)}
		>
			{#each block as move (move.exerciseId)}<Thumb url={move.guide?.thumbnailUrl} />{/each}
		</a>
	{/each}
</nav>

<style>
	.strip {
		margin: var(--space-2) calc(var(--space-4) * -1) 0;
		padding: 2px var(--space-4);
	}
	.strip a {
		grid-auto-flow: column;
		grid-auto-columns: minmax(0, 1fr);
		gap: 2px;
		width: calc(12px + 40px * var(--moves));
	}
	@media (min-width: 48rem) {
		.strip {
			margin-inline: calc(var(--space-8) * -1);
			padding-inline: var(--space-8);
		}
	}
</style>
