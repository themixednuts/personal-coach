<script lang="ts">
	import FieldRow from '#lib/ui/FieldRow.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import SettingsForm from '#lib/ui/SettingsForm.svelte';
	import type { PageProps } from './$types.js';

	/** What the formula for a first range of calories asks. All of it is optional. */
	let { data, form }: PageProps = $props();
	const goal = $derived(data.profile.goal);
	const height = $derived(goal.heightIn);
	const feet = $derived(height === null ? '' : String(Math.floor(height / 12)));
	const inches = $derived(height === null ? '' : String(Math.round((height % 12) * 10) / 10));
	const sexes = [
		['female', 'Female'],
		['male', 'Male'],
		['', 'Rather not say']
	] as const;
</script>

<svelte:head><title>Height, age and sex · Goals</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Height, age and sex" back={{ href: '/goals/targets', label: 'Targets' }} />
	<SettingsForm failure="Couldn't save goals. Try again." version={data.profile.version} message={form?.message}>
		<div class="pc-card is-flush pc-list">
			<FieldRow name="feet" label="Height" unit="ft" min={1} max={9} step={1} value={feet} />
			<FieldRow name="inches" label="and" unit="in" min={0} max={11.9} step="any" value={inches} />
			<FieldRow name="birthYear" label="Year you were born" min={1900} max={2100} step={1} value={goal.birthYear === null ? '' : String(goal.birthYear)} />
			<fieldset class="choice-field">
				<legend class="row-label">Sex, as the formula knows it</legend>
				<div class="pc-seg">
					{#each sexes as [id, label] (id)}
						<label><input type="radio" name="sex" value={id} defaultChecked={(goal.sex ?? '') === id} />{label}</label>
					{/each}
				</div>
			</fieldset>
		</div>
		<p class="helper">
			With your weight they give a first range of calories. The formula was made with these two groups, so it may not fit you. Your own log takes over once it is long enough.
		</p>
	</SettingsForm>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	fieldset {
		min-width: 0;
		margin: 0;
		border: 0;
	}
	.pc-seg {
		display: flex;
	}
	.pc-seg > label {
		flex: 1;
	}
</style>
