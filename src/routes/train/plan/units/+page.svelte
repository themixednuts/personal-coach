<script lang="ts">
	import Choices from '#lib/ui/Choices.svelte';
	import { restChoices, restLabel } from '#lib/fitness/labels.js';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const plan = $derived(data.plan);
	const errors = $derived((form?.errors ?? {}) as Record<string, string>);
	/** A number set by voice stays on offer. */
	const pauseChoices = $derived([...new Set([3, 5, 10, 15, ...(plan.pauseAfterMin ? [plan.pauseAfterMin] : [])])].sort((a, b) => a - b));
</script>

<svelte:head><title>Units & rest · My plan</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Units & rest" back={{ href: '/train/plan', label: 'My plan' }} />
	<SettingsForm failure="Couldn't save your plan. Try again." version={plan.version} message={form?.message}>
		<div class="pc-card is-flush group">
			<Choices
				name="units"
				label="Units"
				options={[
					['lb', 'lb'],
					['kg', 'kg']
				]}
				current={plan.units}
				segmented
				error={errors.units}
			/>
		</div>
		<div class="pc-card is-flush group">
			<Choices
				name="defaultRestSec"
				label="Rest between sets"
				options={[['', 'By goal'], ...restChoices.map((s) => [String(s), restLabel(s)] as const)]}
				current={String(plan.defaultRestSec ?? '')}
				error={errors.defaultRestSec}
			/>
			<Choices
				name="pauseAfterMin"
				label="Pause by itself"
				options={[...pauseChoices.map((m) => [String(m), `After ${m} min`] as const), ['', 'Off']]}
				current={String(plan.pauseAfterMin ?? '')}
				error={errors.pauseAfterMin}
			/>
			<label class="switch-row">
				<span>Warm-up</span>
				<input class="pc-switch" type="checkbox" role="switch" name="includeWarmup" defaultChecked={plan.includeWarmup} />
			</label>
		</div>
		<p class="pc-section-note">
			A workout pauses when nothing happens for the suggested rest and this long after it. Paused time doesn't count as training.
		</p>
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
</style>
