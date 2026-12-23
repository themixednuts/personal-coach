<script lang="ts">
	import { backRegions, frontRegions, type BodyRegion } from './bodyMap';

	type Props = {
		primary: readonly string[];
		secondary?: readonly string[];
		/** Accessible name, e.g. "Barbell back squat muscle map". */
		label: string;
		/** Accessible summary; defaults to the area ids. */
		summary?: string;
		/** Show "Front" / "Back" captions under each figure. */
		captions?: boolean;
		/** Re-run the draw-in animation whenever this changes. */
		replay?: unknown;
		/** One small figure (the side with more highlighted areas), for muscle cards. */
		compact?: boolean;
	};

	let { primary, secondary = [], label, summary, captions = false, replay, compact = false }: Props = $props();

	const primarySet = $derived(new Set(primary));
	const secondarySet = $derived(new Set(secondary.filter((area) => !primarySet.has(area))));

	const all = [
		{ name: 'Front', regions: frontRegions },
		{ name: 'Back', regions: backRegions }
	];
	const lit = (regions: readonly BodyRegion[]) => regions.filter(([id]) => primarySet.has(id)).length;
	const views = $derived(compact ? [lit(backRegions) > lit(frontRegions) ? all[1] : all[0]] : all);

	const tone = (id: string) =>
		primarySet.has(id) ? 'primary' : secondarySet.has(id) ? 'secondary' : 'base';

	const words = (ids: Iterable<string>) => [...ids].map((id) => id.replace('-', ' ')).join(', ');
	const fallback = $derived(
		`Primary: ${words(primarySet)}.${secondarySet.size ? ` Secondary: ${words(secondarySet)}.` : ''}`
	);
</script>

{#snippet figure(regions: readonly BodyRegion[])}
	<svg viewBox="0 0 100 221" aria-hidden="true">
		{#each regions as [id, points], index (index)}
			<polygon {points} data-tone={tone(id)} style:--i={index % 12} />
		{/each}
	</svg>
{/snippet}

<figure class="muscle-map" class:compact role="img" aria-label={`${label}. ${summary ?? fallback}`}>
	{#key replay}
		{#each views as view (view.name)}
			<div class="view">
				{@render figure(view.regions)}
				{#if captions}<span class="caption" aria-hidden="true">{view.name}</span>{/if}
			</div>
		{/each}
	{/key}
</figure>

<style>
	.muscle-map {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-2);
		margin: 0;
	}
	.view {
		display: grid;
		justify-items: center;
		gap: var(--space-1);
		min-width: 0;
	}
	svg {
		width: 100%;
		height: auto;
		overflow: visible;
	}
	.compact {
		grid-template-columns: 1fr;
	}
	polygon {
		fill: var(--surface-3);
		stroke: var(--surface);
		stroke-width: 0.6;
		stroke-linejoin: round;
	}
	polygon[data-tone='secondary'] {
		fill: color-mix(in oklab, var(--done) 35%, var(--surface));
	}
	polygon[data-tone='primary'] {
		fill: var(--done);
	}
	.caption {
		color: var(--ink-3);
		font-size: var(--fs-caption);
	}

	@media (prefers-reduced-motion: no-preference) {
		polygon[data-tone='primary'],
		polygon[data-tone='secondary'] {
			animation: fill-in 520ms var(--ease) both;
			animation-delay: calc(var(--i) * 28ms);
		}
		@keyframes fill-in {
			from {
				fill: var(--surface-3);
			}
		}
	}
</style>
