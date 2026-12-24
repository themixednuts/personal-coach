<script lang="ts">
	/**
	 * The library's two photos of an exercise in one frame, with a slider from one to the other.
	 * They are called start and finish only when somebody checked them against the instructions.
	 * Without JavaScript they stand side by side.
	 */
	import { ramp } from '#lib/lessons/geometry.js';
	import Scrub from '#lib/lessons/Scrub.svelte';

	type Photo = { url: string; shows?: 'start' | 'finish' };
	let { photos, name }: { photos: readonly Photo[]; name: string } = $props();

	const words = $derived(photos[0]?.shows === 'start' ? ['Start', 'Finish'] : ['One photo', 'The other']);
	let at = $state(0);
	/** Most of the way it is one photo or the other: two bodies on top of each other teach nothing. */
	const over = $derived(ramp(at, 0.35, 0.65));
</script>

<div class="pair" class:single={photos.length < 2}>
	<div class="pc-media frame">
		{#each photos.slice(0, 2) as photo, i (photo.url)}
			<figure style:opacity={i ? over : 1} aria-hidden={photos.length > 1 && (at < 0.5) !== (i === 0) ? 'true' : undefined}>
				<img src={photo.url} alt={photo.shows ? `${name}: ${photo.shows}` : name} decoding="async" />
				{#if photos.length > 1}<figcaption>{words[i]}</figcaption>{/if}
			</figure>
		{/each}
	</div>
	{#if photos.length > 1}
		<div class="slide">
			<Scrub bind:value={at} label="Move between the photos" from={words[0]} to={words[1]} says={words[at < 0.5 ? 0 : 1]} stops={[0, 1]} seconds={1.4} quiet />
		</div>
	{/if}
</div>

<style>
	.frame {
		aspect-ratio: 3 / 2;
	}
	figure {
		position: absolute;
		inset: 0;
		margin: 0;
		background: var(--surface-3);
	}
	img {
		width: 100%;
		height: 100%;
		object-fit: contain;
	}
	figcaption {
		position: absolute;
		bottom: var(--space-3);
		left: var(--space-3);
		height: 26px;
		padding: 0 10px;
		border-radius: var(--radius-full);
		background: rgba(11, 11, 15, 0.72);
		color: #fff;
		font-size: 12px;
		line-height: 26px;
		font-weight: 700;
	}
	.slide {
		margin-top: var(--space-2);
	}
	@media (scripting: none) {
		.pair:not(.single) .frame {
			display: grid;
			grid-template-columns: repeat(2, minmax(0, 1fr));
			gap: var(--space-2);
			aspect-ratio: auto;
			border-radius: 0;
			background: none;
		}
		.pair:not(.single) figure {
			position: relative;
			aspect-ratio: 3 / 2;
			border-radius: var(--radius-lg);
			overflow: hidden;
			opacity: 1 !important;
		}
		.slide {
			display: none;
		}
	}
</style>
