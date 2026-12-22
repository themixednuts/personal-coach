<script lang="ts">
	import FieldRow from '#lib/ui/FieldRow.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const goal = $derived(data.profile.goal);
	// After a rejected save, show what was typed rather than the saved value.
	const value = (name: 'weightLb' | 'heightIn' | 'exercise') => {
		const typed = form?.input?.[name];
		if (typed !== undefined) return typed;
		const saved = goal[name];
		return saved === null ? '' : String(saved);
	};
</script>

<svelte:head><title>Body · Goals</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Body" back={{ href: '/goals', label: 'Goals' }} />
	<SettingsForm failure="Couldn't save goals. Try again." version={data.profile.version} message={form?.message}>
		<div class="pc-card is-flush pc-list">
			<FieldRow name="weightLb" label="Target weight" unit="lb" min={1} max={1500} step="any" value={value('weightLb')} />
			<FieldRow name="heightIn" label="Height" unit="in" min={1} max={120} step="any" value={value('heightIn')} />
			<FieldRow name="exercise" label="Focus lift" type="text" maxlength={80} placeholder="Squat" value={value('exercise')} />
		</div>
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
</style>
