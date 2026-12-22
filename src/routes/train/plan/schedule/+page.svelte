<script lang="ts">
	import Choices from '#lib/ui/Choices.svelte';
	import { dayName, weekDays } from '#lib/fitness/labels.js';
	import { minuteChoices } from '#lib/fitness/overrides.js';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const plan = $derived(data.plan);
	const errors = $derived((form?.errors ?? {}) as Record<string, string>);
	const errorFor = (prefix: string) =>
		Object.entries(errors).find(([field]) => field.startsWith(prefix))?.[1];
</script>

<svelte:head><title>Schedule · My plan</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Schedule" back={{ href: '/train/plan', label: 'My plan' }} />
	<SettingsForm failure="Couldn't save your plan. Try again." version={plan.version} message={form?.message}>
		<div class="pc-card is-flush group">
			<Choices
				name="daysPerWeek"
				label="Days per week"
				options={['2', '3', '4', '5', '6'].map((n) => [n, n] as const)}
				current={String(plan.daysPerWeek ?? '')}
				segmented
				error={errorFor('daysPerWeek')}
			/>
			<Choices
				name="preferredDays"
				label="Days"
				options={weekDays.map((d) => [d, dayName[d]] as const)}
				current={plan.preferredDays}
				multiple
				error={errorFor('preferredDays')}
			/>
		</div>
		<div class="pc-card is-flush group">
			<Choices
				name="sessionMinutes"
				label="Session length"
				options={minuteChoices.map((m) => [String(m), `${m} min`] as const)}
				current={String(plan.sessionMinutes ?? '')}
				error={errorFor('sessionMinutes')}
			/>
		</div>
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
</style>
