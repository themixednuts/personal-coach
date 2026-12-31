<script lang="ts">
	import { validCues } from '#lib/fitness/cues.js';
	import Instructions from '#lib/fitness/Instructions.svelte';
	import { areaLabel } from '#lib/fitness/labels.js';
	import MuscleMap from '#lib/fitness/MuscleMap.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { sheetAbout } from '#lib/ui/sheet.svelte.js';
	import Demo from './Demo.svelte';
	import type { Workout } from './workout.svelte.js';

	/** How to do one exercise, without leaving the workout. */
	let { w }: { w: Workout } = $props();
	const move = $derived(w.exercises.find((e) => e.exerciseId === sheetAbout('guide')) ?? null);
	const guide = $derived(move?.guide);
	const clip = $derived(guide?.media.find((m) => m.kind === 'video3d'));
	const names = (areas: readonly string[]) => areas.map((a) => areaLabel[a] ?? a).join(', ');
</script>

<Sheet id="guide" title={move?.name ?? 'Exercise'}>
	{#if move && guide}
		<Demo {guide} name={move.name} />
		<!-- Clip keyframes are the guide when the catalog has them. -->
		{#if !(clip?.kind === 'video3d' && validCues(clip.cues).length)}
			<Instructions steps={guide.instructions} id="guide-how" />
		{/if}
		<div class="pc-card guide-map">
			<MuscleMap
				primary={guide.primaryAreas}
				secondary={guide.secondaryAreas}
				label="{move.name} muscle map"
				captions
				summary="Primary: {names(guide.primaryAreas)}.{guide.secondaryAreas.length ? ` Secondary: ${names(guide.secondaryAreas)}.` : ''}"
			/>
		</div>
		<p class="pc-section-note">{guide.source.attribution || guide.source.name} · {guide.source.license}</p>
	{/if}
</Sheet>

<style>
	.guide-map {
		margin-block: var(--space-3);
		padding-inline: var(--space-10);
	}
</style>
