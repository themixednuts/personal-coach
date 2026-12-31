<script lang="ts">
	import ClipGuide from '#lib/fitness/ClipGuide.svelte';
	import PhotoPair from '#lib/fitness/PhotoPair.svelte';
	import type { Guide } from './rows.js';

	/** How a move looks: its clip, else its photos. Nothing when there is neither. */
	let { guide, name }: { guide: Guide | null; name: string } = $props();
	const clip = $derived(guide?.media.find((m) => m.kind === 'video3d'));
	const photos = $derived(guide?.media.filter((m) => m.kind === 'image') ?? []);
</script>

{#key name}
	{#if clip?.kind === 'video3d'}
		<ClipGuide {name} url={clip.url} posterUrl={clip.posterUrl} cues={clip.cues} />
	{:else if photos.length}
		<PhotoPair {photos} {name} />
	{/if}
{/key}
