<script lang="ts">
	import FieldRow from '#lib/ui/FieldRow.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const goal = $derived(data.profile.goal);
	const value = (name: 'calories' | 'proteinG' | 'fatG') => {
		const typed = form?.input?.[name];
		if (typed !== undefined) return typed;
		const saved = goal[name];
		return saved === null ? '' : String(saved);
	};
</script>

<svelte:head><title>Targets · Goals</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Targets" back={{ href: '/goals', label: 'Goals' }} />
	<SettingsForm failure="Couldn't save goals. Try again." version={data.profile.version} message={form?.message}>
		<div class="pc-card is-flush pc-list">
			<FieldRow name="calories" label="Calories" unit="kcal" grouped value={value('calories')} />
			<FieldRow name="proteinG" label="Protein" unit="g" grouped value={value('proteinG')} />
			<FieldRow name="fatG" label="Fat" unit="g" grouped value={value('fatG')} />
			<div class="carbs">
				<span class="label">Carbs</span>
				<span class="value">
					<output class="pc-num" class:none={data.profile.carbsG === null}>{data.profile.carbsG?.toLocaleString('en-US') ?? '—'}</output>
					<span class="unit" aria-hidden="true">g</span>
				</span>
			</div>
		</div>
		<p class="helper">Carbs calculate from calories, protein, and fat.</p>
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.carbs {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-4);
		min-height: 3.25rem;
		padding: 0 var(--space-4);
	}
	.label {
		color: var(--ink-2);
		font-size: 14px;
		font-weight: var(--weight-medium);
	}
	.value {
		display: flex;
		align-items: baseline;
		gap: var(--space-1);
	}
	output {
		font-weight: var(--weight-bold);
	}
	output.none {
		color: var(--ink-3);
		font-weight: var(--weight-regular);
	}
	.unit {
		min-width: 2rem;
		color: var(--ink-3);
		font-size: var(--fs-footnote);
	}
</style>
