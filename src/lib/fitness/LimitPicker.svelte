<script lang="ts">
	import type { Plan } from '#lib/server/plan.js';
	import { regionLabel, severityLabel } from './labels.js';

	/** Tap an area, then say how careful to be, with a note if it helps. */
	let { limitations }: { limitations: Plan['limitations'] } = $props();
	const of = (region: string) => limitations.find((l) => l.region === region);
</script>

<div class="pc-card is-flush pc-list" role="group" aria-label="Body areas">
	{#each Object.entries(regionLabel) as [region, label] (region)}
		{@const saved = of(region)}
		<div class="area">
			<label class="pick">
				<span class="pc-row__title">{label}</span>
				<input class="pc-switch" type="checkbox" role="switch" name="region" value={region} defaultChecked={saved?.active ?? false} />
			</label>
			<div class="how">
				<div class="pc-seg" role="radiogroup" aria-label={label}>
					{#each Object.entries(severityLabel) as [severity, text] (severity)}
						<label
							><input
								type="radio"
								name="severity:{region}"
								value={severity}
								defaultChecked={(saved?.severity ?? 'modify') === severity}
							/>{text}</label
						>
					{/each}
				</div>
				<input
					class="note"
					name="note:{region}"
					maxlength="200"
					autocomplete="off"
					placeholder="Note, if it helps"
					aria-label="Note for {label.toLowerCase()}"
					defaultValue={saved?.note ?? ''}
				/>
			</div>
		</div>
	{/each}
</div>

<style>
	.pick {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: 3.25rem;
		padding: 0 var(--space-4);
		cursor: pointer;
	}
	.how {
		display: none;
		gap: var(--space-2);
		padding: 0 var(--space-4) var(--space-4);
	}
	.area:has(input[name='region']:checked) .how {
		display: grid;
	}
	.pc-seg {
		display: flex;
	}
	.pc-seg > label {
		flex: 1;
	}
	.note {
		width: 100%;
		min-height: var(--tap);
		padding: 0 var(--space-3);
		border: 0;
		border-radius: var(--radius-sm);
		background: var(--surface-2);
		color: var(--ink);
		font: inherit;
		font-size: 16px;
	}
</style>
