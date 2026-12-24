<script lang="ts">
	/** The small picture on the row that opens a lesson. */
	import type { LessonId } from './index.js';
	import { waterHeat } from './model.js';
	import Onion from './Onion.svelte';
	import Pan from './Pan.svelte';
	import Pot from './Pot.svelte';

	let { id }: { id: LessonId } = $props();
</script>

<span class="thumb {id}" aria-hidden="true">
	{#if id === 'sear'}<Pan heat={0.7} label="" />{:else if id === 'dice'}<Onion at={0.8} label="" />{:else}<Pot burner={0.8} heat={waterHeat(0.8, false)} label="" />{/if}
</span>

<style>
	.thumb {
		flex: none;
		display: grid;
		place-items: center;
		width: 78px;
		height: 56px;
		border-radius: var(--radius-sm);
		overflow: hidden;
		background: var(--accent-tint);
	}
	.dice {
		background: var(--positive-tint);
	}
	.simmer {
		background: var(--energy-tint);
	}
</style>