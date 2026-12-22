<script lang="ts">
	import Choices from '#lib/ui/Choices.svelte';
	import { dayTypeLabel, experienceLabel, goalLabel, splitLabel } from '#lib/fitness/labels.js';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const plan = $derived(data.plan);
	const errors = $derived((form?.errors ?? {}) as Record<string, string>);
</script>

<svelte:head><title>Goal & experience · My plan</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Goal & experience" back={{ href: '/train/plan', label: 'My plan' }} />
	<SettingsForm failure="Couldn't save your plan. Try again." version={plan.version} message={form?.message}>
		<div class="pc-card is-flush group">
			<Choices name="goal" label="Goal" options={Object.entries(goalLabel)} current={plan.goal} error={errors.goal} />
			<Choices
				name="experience"
				label="Experience"
				options={Object.entries(experienceLabel)}
				current={plan.experience ?? ''}
				segmented
				error={errors.experience}
			/>
		</div>
		<div class="pc-card is-flush group">
			<Choices name="splitMode" label="Split" options={Object.entries(splitLabel)} current={plan.splitMode} error={errors.splitMode} />
			<Choices
				name="focus"
				label="Focus"
				options={[['', 'Auto'], ...Object.entries(dayTypeLabel)]}
				current={plan.focus ?? ''}
				error={errors.focus}
			/>
		</div>
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
</style>
