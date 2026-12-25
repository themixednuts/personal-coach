<script lang="ts">
	/**
	 * One measure over some days: a place for every day, so a day without data is a gap. Days that
	 * are still arriving are pale. The band is the owner's own usual range, over the four weeks it is from.
	 */
	import { monthDay } from '#lib/dates.js';
	import type { HealthDay, UsualRange } from '#lib/health.js';
	import { isUnfinished, type Measure } from './measures.js';

	type Props = { days: readonly HealthDay[]; measure: Measure; usual?: UsualRange | null };
	let { days, measure, usual = null }: Props = $props();

	const width = 300;
	const height = 100;
	const points = $derived(
		days.map((day, at) => {
			const value = measure.value(day);
			const spans = measure.chart === 'spans' ? day.heartRate : null;
			return { at, value, low: spans?.lowest ?? value, high: spans?.highest ?? value, pale: isUnfinished(day, measure) };
		})
	);
	const known = $derived(points.filter((p) => p.value !== null) as { at: number; value: number; low: number; high: number; pale: boolean }[]);
	const scale = $derived.by(() => {
		const all = [...known.flatMap((p) => [p.low, p.high]), ...(usual ? [usual.low, usual.high] : [])];
		if (!all.length) return null;
		const high = Math.max(...all);
		const low = measure.chart === 'bars' ? 0 : Math.min(...all);
		const room = measure.chart === 'bars' ? 0 : Math.max((high - low) * 0.15, 1);
		return { low: low - room, span: Math.max(high - low + 2 * room, 1) };
	});
	const slot = $derived(width / Math.max(days.length, 1));
	const bandAt = $derived(Math.max(days.length - 28, 0) * slot);
	const x = (at: number) => (at + 0.5) * slot;
	const y = (value: number) => height - ((value - scale!.low) / scale!.span) * height;
	/** Days in a row, joined by a line; a gap or a pale day ends it. */
	const lines = $derived.by(() => {
		const runs: (typeof known)[] = [];
		for (const point of known.filter((p) => !p.pale)) {
			const run = runs.at(-1);
			if (run && run.at(-1)!.at === point.at - 1) run.push(point);
			else runs.push([point]);
		}
		return runs;
	});
	const dense = $derived(days.length > 60);
	const label = $derived.by(() => {
		if (!known.length) return `${measure.title}: no data in these ${days.length} days`;
		const lowest = measure.text(Math.min(...known.map((p) => p.low)));
		const highest = measure.text(Math.max(...known.map((p) => p.high)));
		return `${measure.title}, ${days.length} days, ${known.length} with data, from ${lowest} to ${highest}`;
	});
</script>

<svg class="chart" viewBox="0 0 {width} {height}" preserveAspectRatio="none" role="img" aria-label={label}>
	<line class="grid" x1="0" x2={width} y1={height} y2={height} />
	{#if scale}
		{#if usual}<rect class="usual" x={bandAt} width={width - bandAt} y={y(usual.high)} height={Math.max(y(usual.low) - y(usual.high), 1)} />{/if}
		{#if measure.chart === 'bars'}
			{#each known as p (p.at)}
				<rect class="bar" class:pale={p.pale} x={x(p.at) - slot * 0.36} width={slot * 0.72} y={Math.min(y(p.value), height - 1)} height={Math.max(height - y(p.value), 1)} />
			{/each}
		{:else if measure.chart === 'spans'}
			{#each known as p (p.at)}
				<rect class="bar" class:pale={p.pale} x={x(p.at) - slot * 0.3} width={slot * 0.6} y={y(p.high)} height={Math.max(y(p.low) - y(p.high), 1)} />
				<path class="average" d="M{x(p.at) - slot * 0.3} {y(p.value)}h{slot * 0.6}" />
			{/each}
		{:else}
			{#each lines as run (run[0].at)}
				{#if run.length > 1}<polyline class="line" points={run.map((p) => `${x(p.at).toFixed(1)},${y(p.value).toFixed(1)}`).join(' ')} />{/if}
				{#if !dense || run.length === 1}{#each run as p (p.at)}<path class="dot" d="M{x(p.at).toFixed(1)} {y(p.value).toFixed(1)}h0" />{/each}{/if}
			{/each}
			{#each known.filter((p) => p.pale) as p (p.at)}<path class="dot pale" d="M{x(p.at).toFixed(1)} {y(p.value).toFixed(1)}h0" />{/each}
		{/if}
	{/if}
</svg>
{#if days.length}
	<p class="axis pc-footnote" aria-hidden="true">
		<span>{monthDay(days[0].day)}</span>
		<span>{monthDay(days.at(-1)!.day)}</span>
	</p>
{/if}

<style>
	.chart {
		display: block;
		width: 100%;
		height: 96px;
		margin-top: var(--space-3);
		overflow: visible;
	}
	.grid {
		stroke: var(--line);
		vector-effect: non-scaling-stroke;
	}
	.usual {
		fill: var(--surface-3);
		opacity: 0.6;
	}
	.bar {
		fill: var(--energy);
	}
	.bar.pale {
		opacity: 0.35;
	}
	.average {
		stroke: var(--surface);
		stroke-width: 2;
		vector-effect: non-scaling-stroke;
	}
	.line {
		fill: none;
		stroke: var(--done);
		stroke-width: 2;
		stroke-linejoin: round;
		vector-effect: non-scaling-stroke;
	}
	/* Zero-length round strokes: the chart stretches with its card, the dots stay round. */
	.dot {
		stroke: var(--done);
		stroke-width: 6;
		stroke-linecap: round;
		vector-effect: non-scaling-stroke;
	}
	.dot.pale {
		stroke: var(--ink-3);
		opacity: 0.6;
	}
	.axis {
		display: flex;
		justify-content: space-between;
		margin-top: var(--space-1);
	}
	@media (forced-colors: active) {
		.bar {
			fill: CanvasText;
		}
		.line,
		.dot {
			stroke: CanvasText;
		}
	}
</style>
