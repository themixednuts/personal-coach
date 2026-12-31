<script lang="ts">
	import { Dumbbell } from '@lucide/svelte';

	/** A move's picture, with a mark under it for when there is none. Fills what it stands in. */
	let { url, size = 18 }: { url: string | null | undefined; size?: number } = $props();
</script>

<span class="thumb">
	<Dumbbell {size} aria-hidden="true" />
	{#if url}<img src={url} alt="" loading="lazy" onerror={(e) => e.currentTarget.remove()} />{/if}
</span>

<style>
	.thumb {
		position: relative;
		display: grid;
		place-items: center;
		width: 100%;
		height: 100%;
		overflow: hidden;
	}
	img {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
</style>
