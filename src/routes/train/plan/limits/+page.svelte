<script lang="ts">
	import LimitPicker from '#lib/fitness/LimitPicker.svelte';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const plan = $derived(data.plan);
	const errors = $derived((form?.errors ?? {}) as Record<string, string>);
	const errorFor = (prefix: string) =>
		Object.entries(errors).find(([field]) => field.startsWith(prefix))?.[1];
</script>

<svelte:head><title>Limitations · My plan</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Limitations" back={{ href: '/train/plan', label: 'My plan' }} />
	<SettingsForm failure="Couldn't save your plan. Try again." version={plan.version} message={form?.message}>
		<LimitPicker limitations={plan.limitations} />
		<p class="helper">Go lighter keeps exercises for that area with a note to use a lighter load. Avoid leaves them out.</p>
		{#if errorFor('limitations')}<p class="pc-error" role="alert">{errorFor('limitations')}</p>{/if}
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
</style>
