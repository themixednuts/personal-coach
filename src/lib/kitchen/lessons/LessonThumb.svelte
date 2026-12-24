<script lang="ts">
	/** The small picture on the row that opens a lesson. */
	import type { LessonId } from './index.js';
	import Block from './Block.svelte';
	import { onion, waterHeat } from './model.js';
	import Onion from './Onion.svelte';
	import Pan from './Pan.svelte';
	import Pot from './Pot.svelte';
	import Probe from './Probe.svelte';
	import Vegetables from './Vegetables.svelte';

	let { id }: { id: LessonId } = $props();
</script>

<span class="thumb {id}" aria-hidden="true">
	{#if id === 'sear'}<Pan heat={0.7} label="" />{:else if id === 'dice'}<Onion at={0.8} label="" />{:else if id === 'heat'}<Vegetables heat={0.5} {...onion('medium', 0.9)} label="" />{:else if id === 'cut'}<Block size="quarter" at={1} label="" />{:else if id === 'done'}<Probe meat="poultry" at={0.6} degrees={165} label="" />{:else}<Pot burner={0.8} heat={waterHeat(0.8, false)} label="" />{/if}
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
	.dice,
	.cut {
		background: var(--positive-tint);
	}
	.simmer {
		background: var(--energy-tint);
	}
</style>