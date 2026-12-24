<script lang="ts">
	import Choices from '#lib/ui/Choices.svelte';
	import { restChoices, restLabel } from '#lib/fitness/labels.js';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const plan = $derived(data.plan);
	const errors = $derived((form?.errors ?? {}) as Record<string, string>);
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
			<label class="switch-row">
				<span>Warm-up</span>
				<input class="pc-switch" type="checkbox" role="switch" name="includeWarmup" defaultChecked={plan.includeWarmup} />
			</label>
		</div>
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
</style>
