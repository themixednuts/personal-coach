<script lang="ts">
	/** The small picture on the row or card that opens a movement lesson. */
	import HingeFigure from './HingeFigure.svelte';
	import type { MoveLessonId } from './index.js';
	import { lower } from './model.js';
	import Trunk from './Trunk.svelte';

	let { id }: { id: MoveLessonId } = $props();
</script>

<span class="thumb" aria-hidden="true">
	{#if id === 'hinge'}<HingeFigure pose={lower('loose', 0.7)} withStick label="" />{:else}<Trunk way="brace" t={1} label="" />{/if}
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
		background: var(--energy-tint);
	}
</style>
