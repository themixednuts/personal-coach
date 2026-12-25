<script lang="ts">
	/** Every day's values in one table, newest first: what the charts show, as numbers. */
	import { dayLabel, fullDate } from '#lib/dates.js';
	import type { HealthDay } from '#lib/health.js';
	import { isUnfinished, measures } from './measures.js';

	let { days, today, label }: { days: readonly HealthDay[]; today: string; label: string } = $props();
	const shown = $derived([...days].reverse());
	const year = $derived(today.slice(0, 4));
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex (a wide table scrolls by keyboard too) -->
<div class="scroll" role="region" aria-label={label} tabindex="0">
	<table class="pc-num">
		<thead>
			<tr>
				<th scope="col">Day</th>
				{#each measures as measure (measure.kind)}<th scope="col">{measure.title}</th>{/each}
			</tr>
		</thead>
		<tbody>
			{#each shown as day (day.day)}
				<tr>
					<th scope="row">{day.day.startsWith(year) ? dayLabel(day.day) : fullDate(day.day)}</th>
					{#each measures as measure (measure.kind)}
						{@const value = measure.value(day)}
						<td>
							{#if value === null}
								{#if isUnfinished(day, measure)}<span class="quiet">not yet</span>{:else}<span class="quiet" aria-hidden="true">–</span><span class="pc-sr">nothing recorded</span>{/if}
							{:else}
								{day.heartRate && measure.kind === 'heart_rate' ? `${day.heartRate.lowest}–${day.heartRate.highest}, average ${value}` : measure.text(value)}
								{#if isUnfinished(day, measure)}<span class="quiet">{day.day === today ? 'so far' : 'incomplete'}</span>{/if}
							{/if}
						</td>
					{/each}
				</tr>
			{/each}
		</tbody>
	</table>
</div>

<style>
	/* It holds the words for screen readers too, which are placed outside the flow. */
	.scroll {
		position: relative;
		overflow-x: auto;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		font-size: 13px;
		line-height: 18px;
		overflow-wrap: normal;
	}
	:is(th, td) {
		padding: 6px 12px 6px 0;
		border-top: 1px solid var(--hairline);
		text-align: left;
		vertical-align: top;
		white-space: nowrap;
	}
	thead th {
		border-top: 0;
		color: var(--ink-3);
		font-size: 12px;
		white-space: normal;
	}
	tbody th {
		font-weight: 600;
	}
	.quiet {
		color: var(--ink-3);
	}
	@media print {
		.scroll {
			overflow: visible;
		}
		table {
			font-size: 8pt;
			line-height: 1.3;
		}
		:is(th, td) {
			padding: 2pt 6pt 2pt 0;
		}
		thead th {
			font-size: 7.5pt;
		}
		thead {
			display: table-header-group;
		}
		tr {
			break-inside: avoid;
		}
	}
</style>
